import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  X,
  ChevronLeft,
  ChevronRight,
  ZoomIn,
  ZoomOut,
  RotateCw,
  Maximize,
  Star,
  FolderOpen,
  Sparkles,
  Trash2,
} from "lucide-react";
import { ImageItem, PsdInfo } from "../types";
import { api, psdPreviewUrl, psdTileUrl, rawImageUrl, thumbUrl } from "../api";
import { formatBytes, formatDimensions } from "../utils/format";

interface LightboxViewerProps {
  items: ImageItem[];
  index: number;
  favoritesSet: Set<string>;
  wheelMode: "zoom" | "navigate";
  cacheVersion: number;
  onIndexChange: (index: number) => void;
  onClose: () => void;
  onToggleFavorite: (path: string) => void;
  onDelete: (path: string) => void;
  onVisualSearch: (path: string) => void;
}

const TILE_SIZE = 512;

export const LightboxViewer: React.FC<LightboxViewerProps> = ({
  items,
  index,
  favoritesSet,
  wheelMode,
  cacheVersion,
  onIndexChange,
  onClose,
  onToggleFavorite,
  onDelete,
  onVisualSearch,
}) => {
  const item = items[index];
  const [zoom, setZoom] = useState(1);
  const [rotation, setRotation] = useState(0);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const [dragging, setDragging] = useState(false);
  const dragStart = useRef({ x: 0, y: 0, ox: 0, oy: 0 });
  const stageRef = useRef<HTMLDivElement>(null);

  // Progressive PSD state
  const [psdInfo, setPsdInfo] = useState<PsdInfo | null>(null);
  const [highResLoaded, setHighResLoaded] = useState(false);

  const resetTransform = useCallback(() => {
    setZoom(1);
    setRotation(0);
    setOffset({ x: 0, y: 0 });
  }, []);

  useEffect(() => {
    resetTransform();
    setHighResLoaded(false);
    setPsdInfo(null);
    if (!item) return;

    if (item.isPsd) {
      api
        .getPsdInfo(item.path)
        .then(setPsdInfo)
        .catch(() => setPsdInfo(null));
    }

    // Neighbor preloading
    const neighbors = [items[index - 1], items[index + 1]].filter(Boolean);
    for (const nb of neighbors) {
      const pre = new Image();
      pre.src = nb.isPsd
        ? psdPreviewUrl(nb.path, 1600, 1600)
        : rawImageUrl(nb.path, cacheVersion);
    }
  }, [item?.path, item?.isPsd, index, items, cacheVersion, resetTransform]);

  const goPrev = useCallback(() => {
    if (index > 0) onIndexChange(index - 1);
  }, [index, onIndexChange]);

  const goNext = useCallback(() => {
    if (index < items.length - 1) onIndexChange(index + 1);
  }, [index, items.length, onIndexChange]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowLeft") goPrev();
      else if (e.key === "ArrowRight") goNext();
      else if (e.key === "+" || e.key === "=") setZoom((z) => Math.min(8, +(z * 1.25).toFixed(2)));
      else if (e.key === "-") setZoom((z) => Math.max(0.2, +(z / 1.25).toFixed(2)));
      else if (e.key === "0") resetTransform();
      else if (e.key.toLowerCase() === "r") setRotation((r) => (r + 90) % 360);
    };
    // Prevent WebView2 default page zoom on Ctrl+Wheel while lightbox is open
    const preventBrowserZoom = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("wheel", preventBrowserZoom, { passive: false });
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("wheel", preventBrowserZoom);
    };
  }, [onClose, goPrev, goNext, resetTransform]);

  // Compute on-demand 512x512 PSD tiles when zoomed >= 1.8 on large PSDs
  const psdTiles = useMemo(() => {
    if (!item?.isPsd || !psdInfo || !psdInfo.fastPath || zoom < 1.8) return [];
    if (psdInfo.width <= 2048 && psdInfo.height <= 2048) return [];
    const cols = Math.ceil(psdInfo.width / TILE_SIZE);
    const rows = Math.ceil(psdInfo.height / TILE_SIZE);
    // Cap tile count to keep viewport responsive
    if (cols * rows > 64) return [];
    const list: { x: number; y: number; w: number; h: number }[] = [];
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        const x = c * TILE_SIZE;
        const y = r * TILE_SIZE;
        const w = Math.min(TILE_SIZE, psdInfo.width - x);
        const h = Math.min(TILE_SIZE, psdInfo.height - y);
        list.push({ x, y, w, h });
      }
    }
    return list;
  }, [item?.isPsd, psdInfo, zoom]);

  if (!item) return null;

  const isFav = favoritesSet.has(item.path);
  const primarySrc = item.isPsd
    ? psdPreviewUrl(item.path, 2048, 2048)
    : rawImageUrl(item.path, cacheVersion);
  const quickThumbSrc = thumbUrl(item.path, 480, cacheVersion);

  const handleWheel = (e: React.WheelEvent) => {
    e.preventDefault();
    const withCtrl = e.ctrlKey || e.metaKey;
    const shouldNavigate = wheelMode === "navigate" ? !withCtrl : withCtrl;
    if (shouldNavigate) {
      if (e.deltaY > 0) goNext();
      else goPrev();
      return;
    }
    const factor = e.deltaY < 0 ? 1.15 : 1 / 1.15;
    setZoom((z) => Math.max(0.2, Math.min(8, +(z * factor).toFixed(3))));
  };

  const handleMouseDown = (e: React.MouseEvent) => {
    if (e.button !== 0) return;
    setDragging(true);
    dragStart.current = { x: e.clientX, y: e.clientY, ox: offset.x, oy: offset.y };
  };

  const handleMouseMove = (e: React.MouseEvent) => {
    if (!dragging) return;
    setOffset({
      x: dragStart.current.ox + (e.clientX - dragStart.current.x),
      y: dragStart.current.oy + (e.clientY - dragStart.current.y),
    });
  };

  const handleMouseUp = () => setDragging(false);

  const filmStart = Math.max(0, index - 12);
  const filmEnd = Math.min(items.length, index + 13);
  const filmItems = items.slice(filmStart, filmEnd);

  return (
    <div className="lightbox-overlay">
      <div className="lightbox-header">
        <div style={{ display: "flex", alignItems: "center", gap: 10, minWidth: 0 }}>
          <span style={{ fontWeight: 600, fontSize: 13.5, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
            {item.name}
          </span>
          <span className="badge">
            {index + 1} / {items.length}
          </span>
          <span style={{ fontSize: 12, color: "#94a3b8" }}>
            {formatDimensions(psdInfo?.width ?? item.width, psdInfo?.height ?? item.height)} ·{" "}
            {formatBytes(item.sizeBytes)}
          </span>
          {item.isPsd && (
            <span className="badge" style={{ background: "rgba(37,99,235,0.35)", color: "#bfdbfe" }}>
              {psdTiles.length > 0
                ? `PSD 瓦片高清 (${psdTiles.length} 块)`
                : highResLoaded
                ? "PSD 流式预览"
                : "PSD 极速缩略图 → 正在流式解码..."}
            </span>
          )}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          <button className="btn btn-icon" title="缩小 (-)" onClick={() => setZoom((z) => Math.max(0.2, +(z / 1.25).toFixed(2)))}>
            <ZoomOut size={15} />
          </button>
          <span style={{ fontSize: 12, minWidth: 48, textAlign: "center", fontVariantNumeric: "tabular-nums" }}>
            {Math.round(zoom * 100)}%
          </span>
          <button className="btn btn-icon" title="放大 (+)" onClick={() => setZoom((z) => Math.min(8, +(z * 1.25).toFixed(2)))}>
            <ZoomIn size={15} />
          </button>
          <button className="btn" title="100% 原始比例" onClick={() => { setZoom(1); setOffset({ x: 0, y: 0 }); }}>
            1:1
          </button>
          <button className="btn btn-icon" title="重置视角 (0)" onClick={resetTransform}>
            <Maximize size={15} />
          </button>
          <button className="btn btn-icon" title="旋转 90° (R)" onClick={() => setRotation((r) => (r + 90) % 360)}>
            <RotateCw size={15} />
          </button>
          <button
            className="btn btn-icon"
            title={isFav ? "取消收藏" : "加入收藏"}
            onClick={() => onToggleFavorite(item.path)}
            style={{ color: isFav ? "#f59e0b" : undefined }}
          >
            <Star size={15} fill={isFav ? "currentColor" : "none"} />
          </button>
          <button className="btn btn-icon" title="以图搜图" onClick={() => { onClose(); onVisualSearch(item.path); }}>
            <Sparkles size={15} />
          </button>
          <button className="btn btn-icon" title="在资源管理器中显示" onClick={() => api.revealInExplorer(item.path)}>
            <FolderOpen size={15} />
          </button>
          <button className="btn btn-danger btn-icon" title="移入回收站" onClick={() => onDelete(item.path)}>
            <Trash2 size={15} />
          </button>
          <button className="btn btn-icon" title="关闭 (Esc)" onClick={onClose}>
            <X size={16} />
          </button>
        </div>
      </div>

      <div
        ref={stageRef}
        className={`lightbox-stage ${dragging ? "dragging" : ""}`}
        onWheel={handleWheel}
        onMouseDown={handleMouseDown}
        onMouseMove={handleMouseMove}
        onMouseUp={handleMouseUp}
        onMouseLeave={handleMouseUp}
        onDoubleClick={() => (zoom === 1 ? setZoom(2) : resetTransform())}
      >
        {index > 0 && (
          <button
            className="lightbox-nav prev"
            onClick={(e) => {
              e.stopPropagation();
              goPrev();
            }}
          >
            <ChevronLeft size={22} />
          </button>
        )}

        <div
          style={{
            position: "relative",
            transform: `translate3d(${offset.x}px, ${offset.y}px, 0) scale(${zoom}) rotate(${rotation}deg)`,
            transition: dragging ? "none" : "transform 0.08s ease-out",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
          }}
        >
          {!highResLoaded && (
            <img
              src={quickThumbSrc}
              alt={item.name}
              draggable={false}
              style={{
                maxWidth: "88vw",
                maxHeight: "76vh",
                objectFit: "contain",
                filter: "blur(2px)",
                position: "absolute",
              }}
            />
          )}
          <img
            src={primarySrc}
            alt={item.name}
            draggable={false}
            onLoad={() => setHighResLoaded(true)}
            style={{
              maxWidth: "88vw",
              maxHeight: "76vh",
              objectFit: "contain",
              opacity: highResLoaded ? 1 : 0,
              transition: "opacity 0.15s ease",
              display: "block",
            }}
          />

          {psdTiles.length > 0 && psdInfo && (
            <div
              style={{
                position: "absolute",
                inset: 0,
                pointerEvents: "none",
              }}
            >
              {psdTiles.map((tile) => (
                <img
                  key={`${tile.x}-${tile.y}`}
                  src={psdTileUrl(item.path, tile.x, tile.y, tile.w, tile.h)}
                  alt=""
                  draggable={false}
                  style={{
                    position: "absolute",
                    left: `${(tile.x / psdInfo.width) * 100}%`,
                    top: `${(tile.y / psdInfo.height) * 100}%`,
                    width: `${(tile.w / psdInfo.width) * 100}%`,
                    height: `${(tile.h / psdInfo.height) * 100}%`,
                  }}
                />
              ))}
            </div>
          )}
        </div>

        {index < items.length - 1 && (
          <button
            className="lightbox-nav next"
            onClick={(e) => {
              e.stopPropagation();
              goNext();
            }}
          >
            <ChevronRight size={22} />
          </button>
        )}
      </div>

      <div className="filmstrip">
        {filmItems.map((fi, i) => {
          const realIdx = filmStart + i;
          return (
            <div
              key={fi.path}
              className={`filmstrip-item ${realIdx === index ? "active" : ""}`}
              onClick={() => onIndexChange(realIdx)}
              title={fi.name}
            >
              <img src={thumbUrl(fi.path, 140, cacheVersion)} alt={fi.name} loading="lazy" />
            </div>
          );
        })}
      </div>
    </div>
  );
};

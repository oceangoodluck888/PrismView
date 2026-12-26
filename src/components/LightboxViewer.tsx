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

const BASE_PREVIEW_MAX = 2560;
const TILE_SIZE = 512;
const MAX_SCALE = 16;

interface VisibleTile {
  key: string;
  x: number;
  y: number;
  w: number;
  h: number;
  dw: number;
  dh: number;
  left: number;
  top: number;
  cssW: number;
  cssH: number;
}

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
  const stageRef = useRef<HTMLDivElement>(null);
  const [stageSize, setStageSize] = useState({ width: 1280, height: 760 });

  // Scale state: "fit" auto-fits to stage; "custom" uses exact image pixel scale (1.0 = 1:1 original pixels)
  const [scaleMode, setScaleMode] = useState<"fit" | "custom">("fit");
  const [customScale, setCustomScale] = useState(1);
  const [rotation, setRotation] = useState(0);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const [dragging, setDragging] = useState(false);
  const dragStart = useRef({ x: 0, y: 0, ox: 0, oy: 0 });

  // Progressive image & PSD state
  const [psdInfo, setPsdInfo] = useState<PsdInfo | null>(null);
  const [loadedNaturalSize, setLoadedNaturalSize] = useState<{ w: number; h: number } | null>(null);
  const [highResLoaded, setHighResLoaded] = useState(false);
  const [loadedTiles, setLoadedTiles] = useState<Set<string>>(() => new Set());

  // Measure stage dimensions reactively for exact fit & viewport tile culling
  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    const update = () => {
      if (el.clientWidth > 0 && el.clientHeight > 0) {
        setStageSize({ width: el.clientWidth, height: el.clientHeight });
      }
    };
    update();
    const obs = new ResizeObserver(update);
    obs.observe(el);
    return () => obs.disconnect();
  }, []);

  const resetTransform = useCallback(() => {
    setScaleMode("fit");
    setRotation(0);
    setOffset({ x: 0, y: 0 });
  }, []);

  useEffect(() => {
    resetTransform();
    setHighResLoaded(false);
    setLoadedNaturalSize(null);
    setPsdInfo(null);
    setLoadedTiles(new Set());
    if (!item) return;

    let cancelled = false;
    if (item.isPsd) {
      api
        .getPsdInfo(item.path)
        .then((info) => {
          if (!cancelled) setPsdInfo(info);
        })
        .catch(() => {
          if (!cancelled) setPsdInfo(null);
        });
    }

    // Wrap-around neighbor preloading with matching preview dimensions so WebView2 cache hits cleanly
    if (items.length > 1) {
      const prevIdx = (index - 1 + items.length) % items.length;
      const nextIdx = (index + 1) % items.length;
      const neighbors =
        prevIdx === nextIdx ? [items[prevIdx]] : [items[prevIdx], items[nextIdx]];
      for (const nb of neighbors) {
        if (!nb) continue;
        const pre = new Image();
        pre.src = nb.isPsd
          ? psdPreviewUrl(nb.path, BASE_PREVIEW_MAX, BASE_PREVIEW_MAX, cacheVersion)
          : rawImageUrl(nb.path, cacheVersion);
      }
    }

    return () => {
      cancelled = true;
    };
  }, [item?.path, item?.isPsd, index, items, cacheVersion, resetTransform]);

  // True original pixel dimensions (for PSD always prefer real PSD header dimensions, never downscaled preview)
  const natW = item?.isPsd
    ? psdInfo?.width ?? item.width ?? loadedNaturalSize?.w ?? 0
    : loadedNaturalSize?.w ?? item?.width ?? 0;
  const natH = item?.isPsd
    ? psdInfo?.height ?? item.height ?? loadedNaturalSize?.h ?? 0
    : loadedNaturalSize?.h ?? item?.height ?? 0;

  const isQuarterTurn = rotation % 180 !== 0;
  const effW = isQuarterTurn ? natH : natW;
  const effH = isQuarterTurn ? natW : natH;

  const fitScale = useMemo(() => {
    if (effW <= 0 || effH <= 0) return 1;
    const availW = Math.max(160, stageSize.width * 0.92);
    const availH = Math.max(160, stageSize.height * 0.92);
    return Math.min(availW / effW, availH / effH, 1);
  }, [effW, effH, stageSize.width, stageSize.height]);

  const minScale = Math.min(0.05, fitScale * 0.25);
  const scale = scaleMode === "fit" ? fitScale : customScale;

  const setZoomCentered = useCallback(
    (nextScaleRaw: number) => {
      const clamped = Math.max(minScale, Math.min(MAX_SCALE, nextScaleRaw));
      setScaleMode("custom");
      setCustomScale(clamped);
    },
    [minScale]
  );

  const zoomAtStagePoint = useCallback(
    (nextScaleRaw: number, pointX: number, pointY: number) => {
      const prevScale = scale;
      const nextScale = Math.max(minScale, Math.min(MAX_SCALE, nextScaleRaw));
      if (prevScale <= 0 || Math.abs(nextScale - prevScale) < 1e-6) return;
      const ratio = nextScale / prevScale;
      setScaleMode("custom");
      setCustomScale(nextScale);
      setOffset((prev) => ({
        x: pointX - (pointX - prev.x) * ratio,
        y: pointY - (pointY - prev.y) * ratio,
      }));
    },
    [scale, minScale]
  );

  const jumpToNative1to1 = useCallback(() => {
    setScaleMode("custom");
    setCustomScale(1);
    setOffset({ x: 0, y: 0 });
  }, []);

  const goPrev = useCallback(() => {
    if (items.length <= 1) return;
    onIndexChange((index - 1 + items.length) % items.length);
  }, [index, items.length, onIndexChange]);

  const goNext = useCallback(() => {
    if (items.length <= 1) return;
    onIndexChange((index + 1) % items.length);
  }, [index, items.length, onIndexChange]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowLeft") goPrev();
      else if (e.key === "ArrowRight") goNext();
      else if (e.key === "+" || e.key === "=") setZoomCentered(scale * 1.25);
      else if (e.key === "-") setZoomCentered(scale / 1.25);
      else if (e.key === "0") resetTransform();
      else if (e.key === "1") jumpToNative1to1();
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
  }, [onClose, goPrev, goNext, resetTransform, jumpToNative1to1, setZoomCentered, scale]);

  const dispW = natW > 0 ? natW * scale : 0;
  const dispH = natH > 0 ? natH * scale : 0;

  // Base preview resolution ratio relative to original PSD pixels
  const basePreviewScale = useMemo(() => {
    if (natW <= 0 || natH <= 0) return 1;
    return Math.min(BASE_PREVIEW_MAX / natW, BASE_PREVIEW_MAX / natH, 1);
  }, [natW, natH]);

  // Viewport-culled multi-level pyramid tiles for PSDs whenever display pixels exceed base preview resolution
  const tileLayer = useMemo<{ level: number; tiles: VisibleTile[] }>(() => {
    if (!item?.isPsd || natW <= 0 || natH <= 0 || dispW <= 0 || dispH <= 0) {
      return { level: 1, tiles: [] };
    }
    // If the entire PSD fits within BASE_PREVIEW_MAX, base preview is already 100% lossless native resolution
    if (basePreviewScale >= 0.999) {
      return { level: 1, tiles: [] };
    }

    const dpr = Math.min(typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1, 2.5);
    const neededScale = scale * dpr;

    // Activate HD tiles as soon as physical screen pixels exceed the base preview's native resolution
    if (neededScale <= basePreviewScale * 1.02) {
      return { level: 1, tiles: [] };
    }

    // Choose power-of-2 pyramid downsample level so every screen pixel gets >= 1.0 source pixel
    let ds = 1;
    if (neededScale >= 0.72) ds = 1;
    else if (neededScale >= 0.36) ds = 2;
    else if (neededScale >= 0.18) ds = 4;
    else ds = 8;

    // Transform the 4 corners of the visible stage into PSD pixel coordinates (handles arbitrary pan + rotation)
    const halfStageW = stageSize.width / 2;
    const halfStageH = stageSize.height / 2;
    const corners: [number, number][] = [
      [-halfStageW - offset.x, -halfStageH - offset.y],
      [halfStageW - offset.x, -halfStageH - offset.y],
      [halfStageW - offset.x, halfStageH - offset.y],
      [-halfStageW - offset.x, halfStageH - offset.y],
    ];

    const rad = (-rotation * Math.PI) / 180;
    const cos = Math.cos(rad);
    const sin = Math.sin(rad);

    let minIx = Infinity;
    let maxIx = -Infinity;
    let minIy = Infinity;
    let maxIy = -Infinity;
    for (const [rx, ry] of corners) {
      const ix = rx * cos - ry * sin;
      const iy = rx * sin + ry * cos;
      if (ix < minIx) minIx = ix;
      if (ix > maxIx) maxIx = ix;
      if (iy < minIy) minIy = iy;
      if (iy > maxIy) maxIy = iy;
    }

    const tileSrc = TILE_SIZE * ds;
    const pad = tileSrc * 0.45;
    const visX0 = Math.max(0, (minIx + dispW / 2) / scale - pad);
    const visY0 = Math.max(0, (minIy + dispH / 2) / scale - pad);
    const visX1 = Math.min(natW, (maxIx + dispW / 2) / scale + pad);
    const visY1 = Math.min(natH, (maxIy + dispH / 2) / scale + pad);

    if (visX1 <= visX0 || visY1 <= visY0) {
      return { level: ds, tiles: [] };
    }

    const c0 = Math.floor(visX0 / tileSrc);
    const c1 = Math.floor((visX1 - 1) / tileSrc);
    const r0 = Math.floor(visY0 / tileSrc);
    const r1 = Math.floor((visY1 - 1) / tileSrc);

    const list: VisibleTile[] = [];
    for (let r = r0; r <= r1; r++) {
      for (let c = c0; c <= c1; c++) {
        if (list.length >= 48) break;
        const x = c * tileSrc;
        const y = r * tileSrc;
        const w = Math.min(tileSrc, natW - x);
        const h = Math.min(tileSrc, natH - y);
        if (w <= 0 || h <= 0) continue;
        const dw = Math.max(1, Math.round(w / ds));
        const dh = Math.max(1, Math.round(h / ds));

        // Snap CSS pixels to integers so adjacent tiles never show 1px seams
        const left = Math.floor((x / natW) * dispW);
        const top = Math.floor((y / natH) * dispH);
        const right = Math.ceil(((x + w) / natW) * dispW);
        const bottom = Math.ceil(((y + h) / natH) * dispH);

        list.push({
          key: `${ds}-${x}-${y}-${w}x${h}`,
          x,
          y,
          w,
          h,
          dw,
          dh,
          left,
          top,
          cssW: Math.max(1, right - left),
          cssH: Math.max(1, bottom - top),
        });
      }
    }

    return { level: ds, tiles: list };
  }, [
    item?.isPsd,
    natW,
    natH,
    dispW,
    dispH,
    basePreviewScale,
    scale,
    stageSize.width,
    stageSize.height,
    offset.x,
    offset.y,
    rotation,
  ]);

  const markTileLoaded = useCallback((tileKey: string) => {
    setLoadedTiles((prev) => {
      if (prev.has(tileKey)) return prev;
      const next = new Set(prev);
      next.add(tileKey);
      return next;
    });
  }, []);

  if (!item) return null;

  const isFav = favoritesSet.has(item.path);
  const fileVersion = cacheVersion * 1000 + (item.modifiedMs % 100000);
  const primarySrc = item.isPsd
    ? psdPreviewUrl(item.path, BASE_PREVIEW_MAX, BASE_PREVIEW_MAX, cacheVersion)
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
    const factor = e.deltaY < 0 ? 1.18 : 1 / 1.18;
    const rect = stageRef.current?.getBoundingClientRect();
    if (rect) {
      const mx = e.clientX - rect.left - rect.width / 2;
      const my = e.clientY - rect.top - rect.height / 2;
      zoomAtStagePoint(scale * factor, mx, my);
    } else {
      setZoomCentered(scale * factor);
    }
  };

  const handleDoubleClick = (e: React.MouseEvent) => {
    if (scaleMode === "fit") {
      const targetScale = fitScale < 0.95 ? 1 : 2;
      const rect = stageRef.current?.getBoundingClientRect();
      if (rect) {
        const mx = e.clientX - rect.left - rect.width / 2;
        const my = e.clientY - rect.top - rect.height / 2;
        zoomAtStagePoint(targetScale, mx, my);
      } else {
        setZoomCentered(targetScale);
      }
    } else {
      resetTransform();
    }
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

  const psdBadgeText = !highResLoaded
    ? "PSD 极速缩略图 → 正在高清解码..."
    : tileLayer.tiles.length > 0
    ? tileLayer.level === 1
      ? `PSD 原图无损 1:1 (${tileLayer.tiles.length} 块)`
      : `PSD 高清瓦片 1:${tileLayer.level} (${tileLayer.tiles.length} 块)`
    : basePreviewScale >= 0.999
    ? "PSD 原图无损"
    : "PSD 高清预览";

  const filmStart = Math.max(0, index - 12);
  const filmEnd = Math.min(items.length, index + 13);
  const filmItems = items.slice(filmStart, filmEnd);

  const allVisibleTilesLoaded =
    tileLayer.tiles.length > 0 && tileLayer.tiles.every((t) => loadedTiles.has(t.key));

  const hasKnownSize = dispW > 0 && dispH > 0;
  const pixelated = scale >= 4;

  return (
    <div className="lightbox-overlay">
      <div className="lightbox-header">
        <div style={{ display: "flex", alignItems: "center", gap: 10, minWidth: 0 }}>
          <span
            style={{
              fontWeight: 600,
              fontSize: 13.5,
              overflow: "hidden",
              textOverflow: "ellipsis",
              whiteSpace: "nowrap",
            }}
          >
            {item.name}
          </span>
          <span className="badge">
            {index + 1} / {items.length}
          </span>
          <span style={{ fontSize: 12, color: "#94a3b8" }}>
            {formatDimensions(natW || null, natH || null)} · {formatBytes(item.sizeBytes)}
          </span>
          {item.isPsd && (
            <span className="badge" style={{ background: "rgba(37,99,235,0.35)", color: "#bfdbfe" }}>
              {psdBadgeText}
            </span>
          )}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          <button
            className="btn btn-icon"
            title="缩小 (-)"
            onClick={() => setZoomCentered(scale / 1.25)}
          >
            <ZoomOut size={15} />
          </button>
          <span
            style={{
              fontSize: 12,
              minWidth: 48,
              textAlign: "center",
              fontVariantNumeric: "tabular-nums",
            }}
          >
            {Math.round(scale * 100)}%
          </span>
          <button
            className="btn btn-icon"
            title="放大 (+)"
            onClick={() => setZoomCentered(scale * 1.25)}
          >
            <ZoomIn size={15} />
          </button>
          <button className="btn" title="100% 原始像素比例 (1)" onClick={jumpToNative1to1}>
            1:1
          </button>
          <button className="btn btn-icon" title="适应窗口 (0)" onClick={resetTransform}>
            <Maximize size={15} />
          </button>
          <button
            className="btn btn-icon"
            title="旋转 90° (R)"
            onClick={() => setRotation((r) => (r + 90) % 360)}
          >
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
          <button
            className="btn btn-icon"
            title="以图搜图"
            onClick={() => {
              onClose();
              onVisualSearch(item.path);
            }}
          >
            <Sparkles size={15} />
          </button>
          <button
            className="btn btn-icon"
            title="在资源管理器中显示"
            onClick={() => api.revealInExplorer(item.path)}
          >
            <FolderOpen size={15} />
          </button>
          <button
            className="btn btn-danger btn-icon"
            title="移入回收站"
            onClick={() => onDelete(item.path)}
          >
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
        onDoubleClick={handleDoubleClick}
      >
        {items.length > 1 && (
          <button
            className="lightbox-nav prev"
            title={index === 0 ? "上一张：跳转到最后一张 (←)" : "上一张 (←)"}
            onClick={(e) => {
              e.stopPropagation();
              goPrev();
            }}
          >
            <ChevronLeft size={22} />
          </button>
        )}

        <div
          style={
            hasKnownSize
              ? {
                  position: "relative",
                  width: dispW,
                  height: dispH,
                  flexShrink: 0,
                  transform: `translate3d(${offset.x}px, ${offset.y}px, 0) rotate(${rotation}deg)`,
                  willChange: dragging ? "transform" : undefined,
                }
              : {
                  position: "relative",
                  transform: `translate3d(${offset.x}px, ${offset.y}px, 0) rotate(${rotation}deg)`,
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                }
          }
        >
          {!highResLoaded && (
            <img
              src={quickThumbSrc}
              alt={item.name}
              draggable={false}
              style={
                hasKnownSize
                  ? {
                      position: "absolute",
                      inset: 0,
                      width: "100%",
                      height: "100%",
                      objectFit: "fill",
                    }
                  : {
                      maxWidth: "88vw",
                      maxHeight: "76vh",
                      objectFit: "contain",
                      position: "absolute",
                    }
              }
            />
          )}

          <img
            src={primarySrc}
            alt={item.name}
            draggable={false}
            decoding="async"
            onLoad={(e) => {
              const imgEl = e.currentTarget;
              if (imgEl.naturalWidth > 0 && imgEl.naturalHeight > 0) {
                setLoadedNaturalSize({ w: imgEl.naturalWidth, h: imgEl.naturalHeight });
              }
              setHighResLoaded(true);
            }}
            style={
              hasKnownSize
                ? {
                    width: "100%",
                    height: "100%",
                    display: "block",
                    opacity: highResLoaded && !allVisibleTilesLoaded ? 1 : 0,
                    imageRendering: pixelated ? "pixelated" : "auto",
                  }
                : {
                    maxWidth: "88vw",
                    maxHeight: "76vh",
                    objectFit: "contain",
                    opacity: highResLoaded ? 1 : 0,
                    display: "block",
                  }
            }
          />

          {tileLayer.tiles.length > 0 && hasKnownSize && (
            <div
              style={{
                position: "absolute",
                inset: 0,
                pointerEvents: "none",
                overflow: "hidden",
              }}
            >
              {tileLayer.tiles.map((tile) => (
                <img
                  key={tile.key}
                  src={psdTileUrl(
                    item.path,
                    tile.x,
                    tile.y,
                    tile.w,
                    tile.h,
                    tile.dw,
                    tile.dh,
                    fileVersion
                  )}
                  alt=""
                  draggable={false}
                  decoding="async"
                  onLoad={() => markTileLoaded(tile.key)}
                  style={{
                    position: "absolute",
                    left: tile.left,
                    top: tile.top,
                    width: tile.cssW,
                    height: tile.cssH,
                    display: "block",
                    imageRendering: pixelated ? "pixelated" : "auto",
                  }}
                />
              ))}
            </div>
          )}
        </div>

        {items.length > 1 && (
          <button
            className="lightbox-nav next"
            title={index === items.length - 1 ? "下一张：回到第一张 (→)" : "下一张 (→)"}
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

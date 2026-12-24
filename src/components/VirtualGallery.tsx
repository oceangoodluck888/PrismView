import React, { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Check, Star } from "lucide-react";
import { Density, ImageItem, ViewMode } from "../types";
import { thumbUrl } from "../api";
import { formatBytes, formatDate, formatDimensions } from "../utils/format";

interface VirtualGalleryProps {
  items: ImageItem[];
  viewMode: ViewMode;
  density: Density;
  selectedPaths: Set<string>;
  activePath: string | null;
  favoritesSet: Set<string>;
  cacheVersion: number;
  onSelect: (item: ImageItem, event: React.MouseEvent) => void;
  onToggleCheck: (path: string, event: React.MouseEvent) => void;
  onOpenLightbox: (index: number) => void;
  onToggleFavorite: (path: string) => void;
  onRequestMetadata: (paths: string[]) => void;
}

const CARD_MIN_WIDTH: Record<Density, number> = {
  compact: 155,
  comfortable: 205,
  spacious: 265,
};

export const VirtualGallery: React.FC<VirtualGalleryProps> = ({
  items,
  viewMode,
  density,
  selectedPaths,
  activePath,
  favoritesSet,
  cacheVersion,
  onSelect,
  onToggleCheck,
  onOpenLightbox,
  onToggleFavorite,
  onRequestMetadata,
}) => {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [containerWidth, setContainerWidth] = useState(960);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    if (el.clientWidth > 0) {
      setContainerWidth(el.clientWidth);
    }
    const obs = new ResizeObserver((entries) => {
      for (const entry of entries) {
        if (entry.contentRect.width > 0) {
          setContainerWidth(entry.contentRect.width);
        }
      }
    });
    obs.observe(el);
    return () => obs.disconnect();
  }, []);

  const columns = useMemo(() => {
    if (viewMode === "list") return 1;
    const usable = Math.max(240, containerWidth - 36);
    const minW = CARD_MIN_WIDTH[density];
    return Math.max(1, Math.floor((usable + 12) / (minW + 12)));
  }, [containerWidth, density, viewMode]);

  const rowCount = useMemo(() => {
    if (viewMode === "list") return items.length;
    return Math.ceil(items.length / columns);
  }, [items.length, columns, viewMode]);

  const estimatedRowHeight = useMemo(() => {
    if (viewMode === "list") return 56;
    const usable = Math.max(240, containerWidth - 36);
    const cardW = (usable - (columns - 1) * 12) / columns;
    // 4:3 thumbnail + 58px card-meta & borders + 14px row gap
    return Math.ceil(cardW * 0.75 + 72);
  }, [viewMode, containerWidth, columns]);

  const rowVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => estimatedRowHeight,
    overscan: 4,
  });

  // Re-measure cached row offsets whenever layout geometry changes so cards never overlap
  useEffect(() => {
    rowVirtualizer.measure();
  }, [estimatedRowHeight, viewMode, columns, rowVirtualizer]);

  const virtualRows = rowVirtualizer.getVirtualItems();

  // Hydrate header-only width/height for currently visible items
  useEffect(() => {
    if (virtualRows.length === 0) return;
    const missing: string[] = [];
    for (const vRow of virtualRows) {
      if (viewMode === "list") {
        const it = items[vRow.index];
        if (it && it.width === null) missing.push(it.path);
      } else {
        const start = vRow.index * columns;
        const end = Math.min(items.length, start + columns);
        for (let i = start; i < end; i++) {
          const it = items[i];
          if (it && it.width === null) missing.push(it.path);
        }
      }
    }
    if (missing.length > 0) {
      onRequestMetadata(missing.slice(0, 80));
    }
  }, [virtualRows, items, columns, viewMode, onRequestMetadata]);

  const thumbDim = density === "compact" ? 280 : density === "comfortable" ? 360 : 480;

  return (
    <div ref={scrollRef} className="virtual-scroll">
      <div
        style={{
          height: rowVirtualizer.getTotalSize(),
          width: "100%",
          position: "relative",
        }}
      >
        {virtualRows.map((vRow) => {
          if (viewMode === "list") {
            const item = items[vRow.index];
            if (!item) return null;
            const isSel = selectedPaths.has(item.path) || activePath === item.path;
            const isFav = favoritesSet.has(item.path);
            return (
              <div
                key={item.path}
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  transform: `translateY(${vRow.start}px)`,
                }}
              >
                <div
                  className={`list-row ${isSel ? "selected" : ""}`}
                  onClick={(e) => onSelect(item, e)}
                  onDoubleClick={() => onOpenLightbox(vRow.index)}
                >
                  <button
                    className="btn-icon"
                    style={{
                      width: 22,
                      height: 22,
                      borderRadius: 6,
                      border: "1px solid var(--border-strong)",
                      background: selectedPaths.has(item.path) ? "var(--accent)" : "transparent",
                      color: "#fff",
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "center",
                      cursor: "pointer",
                    }}
                    onClick={(e) => onToggleCheck(item.path, e)}
                  >
                    {selectedPaths.has(item.path) && <Check size={13} />}
                  </button>
                  <img
                    className="list-thumb"
                    src={thumbUrl(item.path, 160, cacheVersion)}
                    alt=""
                    loading="lazy"
                    decoding="async"
                    onError={(e) => {
                      e.currentTarget.style.visibility = "hidden";
                    }}
                  />
                  <div style={{ minWidth: 0 }}>
                    <div className="card-name">{item.name}</div>
                    <div style={{ fontSize: 11, color: "var(--text-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                      {item.relativePath}
                    </div>
                  </div>
                  <span style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>{item.extension}</span>
                  <span style={{ fontSize: 11.5, color: "var(--text-secondary)", fontVariantNumeric: "tabular-nums" }}>
                    {formatDimensions(item.width, item.height)}
                  </span>
                  <span style={{ fontSize: 11.5, color: "var(--text-secondary)", fontVariantNumeric: "tabular-nums" }}>
                    {formatBytes(item.sizeBytes)}
                  </span>
                  <span style={{ fontSize: 11.5, color: "var(--text-muted)", fontVariantNumeric: "tabular-nums" }}>
                    {formatDate(item.modifiedMs)}
                  </span>
                  <button
                    className="btn btn-ghost btn-icon"
                    style={{ color: isFav ? "var(--amber)" : "var(--text-muted)" }}
                    onClick={(e) => {
                      e.stopPropagation();
                      onToggleFavorite(item.path);
                    }}
                  >
                    <Star size={15} fill={isFav ? "currentColor" : "none"} />
                  </button>
                </div>
              </div>
            );
          }

          const startIdx = vRow.index * columns;
          const rowItems = items.slice(startIdx, startIdx + columns);

          return (
            <div
              key={vRow.key}
              className="grid-row"
              style={{
                position: "absolute",
                top: 0,
                left: 0,
                width: "100%",
                transform: `translateY(${vRow.start}px)`,
                gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
                paddingBottom: 14,
                boxSizing: "border-box",
              }}
            >
              {rowItems.map((item, offset) => {
                const absIndex = startIdx + offset;
                const isSel = selectedPaths.has(item.path) || activePath === item.path;
                const isFav = favoritesSet.has(item.path);
                return (
                  <div
                    key={item.path}
                    className={`img-card ${isSel ? "selected" : ""}`}
                    onClick={(e) => onSelect(item, e)}
                    onDoubleClick={() => onOpenLightbox(absIndex)}
                  >
                    <div className="thumb-wrap">
                      <img
                        src={thumbUrl(item.path, thumbDim, cacheVersion)}
                        alt=""
                        loading="lazy"
                        decoding="async"
                        onError={(e) => {
                          e.currentTarget.style.visibility = "hidden";
                        }}
                      />
                      <span className={`ext-badge ${item.isPsd ? "psd" : ""}`}>
                        {item.extension}
                      </span>
                      <button
                        className={`fav-btn ${isFav ? "active" : ""}`}
                        title={isFav ? "取消收藏" : "加入收藏"}
                        onClick={(e) => {
                          e.stopPropagation();
                          onToggleFavorite(item.path);
                        }}
                      >
                        <Star size={14} fill={isFav ? "currentColor" : "none"} />
                      </button>
                      <button
                        className="check-dot"
                        title="多选"
                        onClick={(e) => onToggleCheck(item.path, e)}
                      >
                        {selectedPaths.has(item.path) && <Check size={13} />}
                      </button>
                    </div>
                    <div className="card-meta">
                      <div className="card-name" title={item.name}>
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
          );
        })}
      </div>
    </div>
  );
};

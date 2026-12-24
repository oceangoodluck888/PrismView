import React, { useEffect, useState } from "react";
import { Star, Trash2, AlertTriangle, RefreshCw, FolderOpen } from "lucide-react";
import { FavoriteInvalidItem, ImageItem } from "../types";
import { api, thumbUrl } from "../api";
import { formatBytes, formatDimensions } from "../utils/format";

interface FavoritesViewProps {
  favoritePaths: string[];
  cacheVersion: number;
  onToggleFavorite: (path: string) => void;
  onRemoveInvalid: (paths: string[]) => void;
  onFocusItem?: (item: ImageItem) => void;
  onOpenLightbox: (items: ImageItem[], index: number) => void;
}

export const FavoritesView: React.FC<FavoritesViewProps> = ({
  favoritePaths,
  cacheVersion,
  onToggleFavorite,
  onRemoveInvalid,
  onFocusItem,
  onOpenLightbox,
}) => {
  const [items, setItems] = useState<ImageItem[]>([]);
  const [invalid, setInvalid] = useState<FavoriteInvalidItem[]>([]);
  const [loading, setLoading] = useState(false);

  const load = async () => {
    if (favoritePaths.length === 0) {
      setItems([]);
      setInvalid([]);
      return;
    }
    setLoading(true);
    try {
      const res = await api.resolveFavorites(favoritePaths);
      setItems(res.items);
      setInvalid(res.invalid);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, [favoritePaths]);

  return (
    <div className="page-scroll">
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
        <div>
          <h2 style={{ fontSize: 18, fontWeight: 700 }}>收藏夹</h2>
          <p style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 2 }}>
            共收藏 {items.length} 张有效图片
            {invalid.length > 0 ? `，检测到 ${invalid.length} 条失效路径` : ""}
          </p>
        </div>
        <div style={{ display: "flex", gap: 8 }}>
          {invalid.length > 0 && (
            <button
              className="btn btn-danger"
              onClick={() => onRemoveInvalid(invalid.map((i) => i.path))}
            >
              <Trash2 size={14} />
              一键清理 {invalid.length} 条失效收藏
            </button>
          )}
          <button className="btn" onClick={load} disabled={loading}>
            <RefreshCw size={14} />
            刷新校验
          </button>
        </div>
      </div>

      {invalid.length > 0 && (
        <div className="panel-card" style={{ borderColor: "rgba(245, 158, 11, 0.35)" }}>
          <div style={{ display: "flex", alignItems: "center", gap: 8, color: "var(--amber)", fontSize: 13, fontWeight: 600 }}>
            <AlertTriangle size={15} />
            以下收藏文件已移动或删除
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 4, maxHeight: 140, overflowY: "auto" }}>
            {invalid.map((inv) => (
              <div key={inv.path} style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                {inv.path} — <span style={{ color: "var(--amber)" }}>{inv.reason}</span>
              </div>
            ))}
          </div>
        </div>
      )}

      {items.length === 0 ? (
        <div className="empty-state">
          <Star size={36} color="var(--text-muted)" />
          <div>还没有收藏图片</div>
          <div style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
            在图库卡片右上角或看图灯箱中点击星标即可收藏
          </div>
        </div>
      ) : (
        <div
          className="grid-row"
          style={{ gridTemplateColumns: "repeat(auto-fill, minmax(210px, 1fr))" }}
        >
          {items.map((item, idx) => (
            <div
              key={item.path}
              className="img-card"
              onMouseEnter={() => onFocusItem?.(item)}
              onClick={() => {
                onFocusItem?.(item);
                onOpenLightbox(items, idx);
              }}
            >
              <div className="thumb-wrap">
                <img
                  src={thumbUrl(item.path, 360, cacheVersion)}
                  alt={item.name}
                  loading="lazy"
                />
                <span className={`ext-badge ${item.isPsd ? "psd" : ""}`}>{item.extension}</span>
                <button
                  className="fav-btn active"
                  title="取消收藏"
                  onClick={(e) => {
                    e.stopPropagation();
                    onToggleFavorite(item.path);
                  }}
                >
                  <Star size={14} fill="currentColor" />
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
                <button
                  className="btn btn-ghost"
                  style={{ padding: "4px 6px", fontSize: 11, justifyContent: "flex-start", marginTop: 2 }}
                  onClick={(e) => {
                    e.stopPropagation();
                    api.revealInExplorer(item.path);
                  }}
                >
                  <FolderOpen size={12} />
                  打开所在位置
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
};

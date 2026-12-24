import React, { useEffect, useState } from "react";
import {
  Star,
  FolderOpen,
  Copy,
  Sparkles,
  Trash2,
  Edit3,
  Check,
  X,
  Maximize2,
} from "lucide-react";
import { ImageItem, PsdInfo } from "../types";
import { api, thumbUrl } from "../api";
import { colorModeLabel, formatBytes, formatDate, formatDimensions } from "../utils/format";

interface InspectorPanelProps {
  item: ImageItem | null;
  isFavorite: boolean;
  cacheVersion: number;
  onOpenLightbox: () => void;
  onToggleFavorite: (path: string) => void;
  onRename: (sourcePath: string, newName: string) => Promise<void>;
  onDelete: (path: string) => void;
  onVisualSearchByImage: (path: string) => void;
  onCopyText: (text: string, label: string) => void;
}

export const InspectorPanel: React.FC<InspectorPanelProps> = ({
  item,
  isFavorite,
  cacheVersion,
  onOpenLightbox,
  onToggleFavorite,
  onRename,
  onDelete,
  onVisualSearchByImage,
  onCopyText,
}) => {
  const [editing, setEditing] = useState(false);
  const [draftName, setDraftName] = useState("");
  const [psdInfo, setPsdInfo] = useState<PsdInfo | null>(null);
  const [renaming, setRenaming] = useState(false);

  useEffect(() => {
    setEditing(false);
    setDraftName(item?.name ?? "");
    setPsdInfo(null);
    if (item?.isPsd) {
      api
        .getPsdInfo(item.path)
        .then(setPsdInfo)
        .catch(() => setPsdInfo(null));
    }
  }, [item?.path, item?.isPsd, item?.name]);

  if (!item) {
    return (
      <aside className="inspector">
        <div className="empty-state" style={{ padding: 16 }}>
          <div style={{ fontSize: 13 }}>选择任意图片查看详情</div>
          <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
            支持快速重命名、PSD 通道信息与以图搜图
          </div>
        </div>
      </aside>
    );
  }

  const commitRename = async () => {
    const trimmed = draftName.trim();
    if (!trimmed || trimmed === item.name) {
      setEditing(false);
      return;
    }
    setRenaming(true);
    try {
      await onRename(item.path, trimmed);
      setEditing(false);
    } finally {
      setRenaming(false);
    }
  };

  return (
    <aside className="inspector">
      <div className="inspector-preview" onClick={onOpenLightbox} title="点击全屏预览">
        <img src={thumbUrl(item.path, 520, cacheVersion)} alt={item.name} />
      </div>

      <div>
        {editing ? (
          <div style={{ display: "flex", gap: 6 }}>
            <input
              className="input"
              style={{ flex: 1 }}
              autoFocus
              value={draftName}
              onChange={(e) => setDraftName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitRename();
                if (e.key === "Escape") setEditing(false);
              }}
            />
            <button className="btn btn-primary btn-icon" disabled={renaming} onClick={commitRename}>
              <Check size={14} />
            </button>
            <button className="btn btn-icon" onClick={() => setEditing(false)}>
              <X size={14} />
            </button>
          </div>
        ) : (
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
            <div
              style={{
                fontSize: 14,
                fontWeight: 600,
                wordBreak: "break-all",
              }}
            >
              {item.name}
            </div>
            <button
              className="btn btn-ghost btn-icon"
              title="重命名"
              onClick={() => {
                setDraftName(item.name);
                setEditing(true);
              }}
            >
              <Edit3 size={14} />
            </button>
          </div>
        )}
      </div>

      <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 6 }}>
        <button className="btn btn-primary" onClick={onOpenLightbox}>
          <Maximize2 size={14} />
          全屏看图
        </button>
        <button className="btn" onClick={() => onToggleFavorite(item.path)}>
          <Star size={14} fill={isFavorite ? "var(--amber)" : "none"} color={isFavorite ? "var(--amber)" : "currentColor"} />
          {isFavorite ? "已收藏" : "收藏"}
        </button>
        <button className="btn" onClick={() => onVisualSearchByImage(item.path)}>
          <Sparkles size={14} />
          以图搜图
        </button>
        <button className="btn" onClick={() => api.revealInExplorer(item.path)}>
          <FolderOpen size={14} />
          打开位置
        </button>
        <button className="btn" onClick={() => onCopyText(item.name, "文件名")}>
          <Copy size={14} />
          复制名称
        </button>
        <button className="btn" onClick={() => onCopyText(item.path, "完整路径")}>
          <Copy size={14} />
          复制路径
        </button>
      </div>

      <div className="meta-table">
        <div className="meta-row">
          <span className="k">格式</span>
          <span className="v">{item.extension}</span>
        </div>
        <div className="meta-row">
          <span className="k">尺寸</span>
          <span className="v">{formatDimensions(item.width, item.height)}</span>
        </div>
        <div className="meta-row">
          <span className="k">文件大小</span>
          <span className="v">{formatBytes(item.sizeBytes)}</span>
        </div>
        <div className="meta-row">
          <span className="k">修改时间</span>
          <span className="v">{formatDate(item.modifiedMs)}</span>
        </div>
        <div className="meta-row">
          <span className="k">相对路径</span>
          <span className="v">{item.relativePath}</span>
        </div>
      </div>

      {psdInfo && (
        <div className="panel-card" style={{ padding: 12, gap: 6 }}>
          <div style={{ fontSize: 12, fontWeight: 600, color: "var(--accent-hover)" }}>
            PSD 流式解码信息
          </div>
          <div className="meta-table" style={{ fontSize: 12 }}>
            <div className="meta-row">
              <span className="k">色彩 / 位深</span>
              <span className="v">
                {colorModeLabel(psdInfo.colorMode)} · {psdInfo.depth}-bit · {psdInfo.channels}ch
              </span>
            </div>
            <div className="meta-row">
              <span className="k">压缩方式</span>
              <span className="v">{psdInfo.compression}</span>
            </div>
            <div className="meta-row">
              <span className="k">流式快路径</span>
              <span className="v">{psdInfo.fastPath ? "已启用 (O(1) 跳图层)" : "兼容解码"}</span>
            </div>
            <div className="meta-row">
              <span className="k">内嵌缩略图</span>
              <span className="v">{psdInfo.hasThumbnail ? "可用" : "无 (实时生成)"}</span>
            </div>
          </div>
        </div>
      )}

      <div style={{ marginTop: "auto" }}>
        <button className="btn btn-danger" style={{ width: "100%" }} onClick={() => onDelete(item.path)}>
          <Trash2 size={14} />
          移入回收站
        </button>
      </div>
    </aside>
  );
};

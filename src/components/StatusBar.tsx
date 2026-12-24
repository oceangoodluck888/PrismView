import React, { useMemo } from "react";
import { Copy, FolderOpen, FileImage, CheckCircle2, Loader2 } from "lucide-react";
import { ImageItem } from "../types";
import { formatBytes, formatDate, formatDimensions } from "../utils/format";

interface StatusBarProps {
  rootPath: string | null;
  activeItem: ImageItem | null;
  selectedPaths: Set<string>;
  filteredImages: ImageItem[];
  totalImages: ImageItem[];
  scanning: boolean;
  scanElapsedMs: number | null;
  onCopyPath: (path: string) => void;
  onRevealInExplorer: (path: string) => void;
}

export const StatusBar: React.FC<StatusBarProps> = ({
  rootPath,
  activeItem,
  selectedPaths,
  filteredImages,
  totalImages,
  scanning,
  scanElapsedMs,
  onCopyPath,
  onRevealInExplorer,
}) => {
  const { selectedCount, selectedTotalBytes } = useMemo(() => {
    if (selectedPaths.size === 0) return { selectedCount: 0, selectedTotalBytes: 0 };
    let bytes = 0;
    for (const img of totalImages) {
      if (selectedPaths.has(img.path)) {
        bytes += img.sizeBytes;
      }
    }
    return { selectedCount: selectedPaths.size, selectedTotalBytes: bytes };
  }, [selectedPaths, totalImages]);

  const activeIndex = useMemo(() => {
    if (!activeItem) return -1;
    return filteredImages.findIndex((i) => i.path === activeItem.path);
  }, [activeItem, filteredImages]);

  const psdCount = useMemo(
    () => totalImages.reduce((acc, i) => acc + (i.isPsd ? 1 : 0), 0),
    [totalImages]
  );

  const displayPath = activeItem?.path ?? rootPath;

  return (
    <footer className="status-bar">
      <div className="status-left">
        {activeItem ? (
          <>
            <FileImage size={13} className="status-icon" />
            <span
              className="status-path"
              title={`点击复制完整路径：\n${activeItem.path}`}
              onClick={() => onCopyPath(activeItem.path)}
            >
              {activeItem.path}
            </span>
            <button
              className="status-action-btn"
              title="复制文件完整路径"
              onClick={() => onCopyPath(activeItem.path)}
            >
              <Copy size={12} />
            </button>
            <button
              className="status-action-btn"
              title="在资源管理器中定位该文件"
              onClick={() => onRevealInExplorer(activeItem.path)}
            >
              <FolderOpen size={12} />
              <span>打开位置</span>
            </button>
          </>
        ) : (
          <>
            <FolderOpen size={13} className="status-icon" />
            <span
              className="status-path"
              title={displayPath ?? "未选择目录"}
              onClick={() => displayPath && onCopyPath(displayPath)}
            >
              {displayPath ?? "未选择目录 — 请在左侧打开文件夹"}
            </span>
          </>
        )}
      </div>

      <div className="status-right">
        {selectedCount > 1 ? (
          <span className="status-chip status-chip-accent">
            已选 {selectedCount} 项 · {formatBytes(selectedTotalBytes)}
          </span>
        ) : activeItem ? (
          <>
            {activeIndex >= 0 && (
              <span className="status-item" title="当前在筛选列表中的序号">
                {activeIndex + 1} / {filteredImages.length}
              </span>
            )}
            <span className="status-sep" />
            <span className={`status-chip ${activeItem.isPsd ? "status-chip-psd" : ""}`}>
              {activeItem.extension || "IMG"}
            </span>
            <span className="status-item">{formatDimensions(activeItem.width, activeItem.height)}</span>
            <span className="status-sep" />
            <span className="status-item">{formatBytes(activeItem.sizeBytes)}</span>
            <span className="status-sep" />
            <span className="status-item" title="修改时间">
              {formatDate(activeItem.modifiedMs)}
            </span>
          </>
        ) : null}

        <span className="status-sep" />

        {scanning ? (
          <span className="status-item status-scanning">
            <Loader2 size={12} className="spin" />
            扫描中 ({totalImages.length})
          </span>
        ) : (
          <span className="status-item" title={scanElapsedMs !== null ? `上次扫描耗时 ${scanElapsedMs}ms` : undefined}>
            <CheckCircle2 size={12} style={{ color: "var(--emerald)", opacity: 0.85 }} />
            <span>
              {filteredImages.length === totalImages.length
                ? `共 ${totalImages.length} 张`
                : `显示 ${filteredImages.length} / ${totalImages.length} 张`}
              {psdCount > 0 ? ` · PSD ${psdCount}` : ""}
            </span>
          </span>
        )}
      </div>
    </footer>
  );
};

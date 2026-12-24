import React, { useEffect, useState } from "react";
import { X, AlertCircle, CheckCircle2 } from "lucide-react";
import { BatchRenameOptions, BatchRenamePreviewResult, FileOpResult } from "../types";
import { api } from "../api";

interface BatchRenameModalProps {
  sourcePaths: string[];
  rootPath: string | null;
  onClose: () => void;
  onCompleted: (res: FileOpResult) => void;
}

export const BatchRenameModal: React.FC<BatchRenameModalProps> = ({
  sourcePaths,
  rootPath,
  onClose,
  onCompleted,
}) => {
  const [options, setOptions] = useState<BatchRenameOptions>({
    pattern: "",
    replacement: "",
    prefix: "",
    suffix: "_{index}",
    startIndex: 1,
    padding: 3,
    caseSensitive: false,
  });
  const [preview, setPreview] = useState<BatchRenamePreviewResult | null>(null);
  const [running, setRunning] = useState(false);

  useEffect(() => {
    let active = true;
    const timer = setTimeout(() => {
      api.previewBatchRename(sourcePaths, options).then((res) => {
        if (active) setPreview(res);
      });
    }, 120);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [sourcePaths, options]);

  const handleExecute = async () => {
    if (!preview || preview.hasBlockingErrors) return;
    setRunning(true);
    try {
      const res = await api.executeBatchRename(preview.items, rootPath);
      onCompleted(res);
      onClose();
    } finally {
      setRunning(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-panel" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <div>
            <h3 style={{ fontSize: 15.5, fontWeight: 700 }}>
              批量重命名 ({sourcePaths.length} 个文件)
            </h3>
            <p style={{ fontSize: 12, color: "var(--text-muted)", marginTop: 2 }}>
              支持正则替换以及模板占位符 {"{name}"}、{"{index}"}、{"{ext}"}
            </p>
          </div>
          <button className="btn btn-ghost btn-icon" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body">
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
            <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
              正则匹配 (留空保留原文件名)
              <input
                className="input"
                placeholder="例如：^IMG_|\\s+"
                value={options.pattern}
                onChange={(e) => setOptions({ ...options, pattern: e.target.value })}
              />
            </label>
            <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
              替换为
              <input
                className="input"
                placeholder="例如：_"
                value={options.replacement}
                onChange={(e) => setOptions({ ...options, replacement: e.target.value })}
              />
            </label>
            <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
              前缀
              <input
                className="input"
                placeholder="例如：banner_"
                value={options.prefix}
                onChange={(e) => setOptions({ ...options, prefix: e.target.value })}
              />
            </label>
            <label style={{ display: "flex", flexDirection: "column", gap: 4, fontSize: 12 }}>
              后缀
              <input
                className="input"
                placeholder="例如：_{index}"
                value={options.suffix}
                onChange={(e) => setOptions({ ...options, suffix: e.target.value })}
              />
            </label>
          </div>

          <div style={{ display: "flex", alignItems: "center", gap: 14, flexWrap: "wrap", fontSize: 12 }}>
            <label style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
              起始序号
              <input
                className="input"
                style={{ width: 72 }}
                type="number"
                value={options.startIndex}
                onChange={(e) => setOptions({ ...options, startIndex: Number(e.target.value) || 0 })}
              />
            </label>
            <label style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
              补零位数
              <input
                className="input"
                style={{ width: 64 }}
                type="number"
                min={0}
                max={8}
                value={options.padding}
                onChange={(e) => setOptions({ ...options, padding: Math.max(0, Number(e.target.value) || 0) })}
              />
            </label>
            <label style={{ display: "inline-flex", alignItems: "center", gap: 6, cursor: "pointer" }}>
              <input
                type="checkbox"
                checked={options.caseSensitive}
                onChange={(e) => setOptions({ ...options, caseSensitive: e.target.checked })}
              />
              区分大小写
            </label>
          </div>

          <div
            style={{
              border: "1px solid var(--border-subtle)",
              borderRadius: 10,
              maxHeight: 280,
              overflowY: "auto",
            }}
          >
            {preview?.items.map((row) => {
              const bad = row.status === "invalid" || row.status === "exists" || row.status === "duplicate";
              return (
                <div
                  key={row.sourcePath}
                  style={{
                    display: "grid",
                    gridTemplateColumns: "1fr 24px 1fr auto",
                    alignItems: "center",
                    gap: 8,
                    padding: "7px 12px",
                    fontSize: 12,
                    borderBottom: "1px solid var(--border-subtle)",
                    background: bad ? "rgba(239,68,68,0.08)" : undefined,
                  }}
                >
                  <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", color: "var(--text-secondary)" }}>
                    {row.originalName}
                  </span>
                  <span style={{ color: "var(--text-muted)", textAlign: "center" }}>→</span>
                  <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", fontWeight: 500 }}>
                    {row.targetName}
                  </span>
                  <span style={{ display: "inline-flex", alignItems: "center", gap: 4, color: bad ? "#f87171" : "var(--emerald)" }}>
                    {bad ? <AlertCircle size={13} /> : <CheckCircle2 size={13} />}
                    {row.reason ?? (row.status === "unchanged" ? "无变化" : "就绪")}
                  </span>
                </div>
              );
            })}
          </div>
        </div>

        <div className="modal-footer">
          <button className="btn" onClick={onClose}>
            取消
          </button>
          <button
            className="btn btn-primary"
            disabled={!preview || preview.hasBlockingErrors || running}
            onClick={handleExecute}
          >
            {running ? "正在执行..." : "确认批量重命名"}
          </button>
        </div>
      </div>
    </div>
  );
};

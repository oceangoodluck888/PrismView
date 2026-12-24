import React, { useEffect, useState } from "react";
import { X, Trash2, Image as ImageIcon, RefreshCw } from "lucide-react";
import { AppSettings, CacheStats, Density } from "../types";
import { api } from "../api";
import { formatBytes } from "../utils/format";

interface SettingsModalProps {
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  onCacheCleared: () => void;
  onClose: () => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  onChange,
  onCacheCleared,
  onClose,
}) => {
  const [cacheStats, setCacheStats] = useState<CacheStats | null>(null);
  const [clearing, setClearing] = useState(false);

  const loadStats = () => {
    api.getCacheStats().then(setCacheStats).catch(() => null);
  };

  useEffect(() => {
    loadStats();
  }, []);

  const handleClearCache = async () => {
    setClearing(true);
    try {
      const next = await api.clearCache();
      setCacheStats(next);
      onCacheCleared();
    } finally {
      setClearing(false);
    }
  };

  const pickBgImage = async () => {
    const file = await api.pickImageFile();
    if (file) {
      onChange({ ...settings, bgImagePath: file });
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-panel" style={{ maxWidth: 560 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h3 style={{ fontSize: 15.5, fontWeight: 700 }}>外观与缓存设置</h3>
          <button className="btn btn-ghost btn-icon" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body">
          <div className="panel-card">
            <div style={{ fontWeight: 600, fontSize: 13 }}>主题与布局</div>
            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
              <label style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 12 }}>
                界面主题
                <select
                  className="select"
                  value={settings.theme}
                  onChange={(e) =>
                    onChange({ ...settings, theme: e.target.value as "dark" | "light" })
                  }
                >
                  <option value="dark">深色工作室 (Dark)</option>
                  <option value="light">浅色极简 (Light)</option>
                </select>
              </label>

              <label style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 12 }}>
                网格密度
                <select
                  className="select"
                  value={settings.density}
                  onChange={(e) =>
                    onChange({ ...settings, density: e.target.value as Density })
                  }
                >
                  <option value="compact">紧凑（每行更多）</option>
                  <option value="comfortable">标准</option>
                  <option value="spacious">大图预览</option>
                </select>
              </label>

              <label style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 12 }}>
                灯箱滚轮行为
                <select
                  className="select"
                  value={settings.wheelMode}
                  onChange={(e) =>
                    onChange({ ...settings, wheelMode: e.target.value as "zoom" | "navigate" })
                  }
                >
                  <option value="zoom">滚轮缩放图片（Ctrl+滚轮切图）</option>
                  <option value="navigate">滚轮切换上/下一张（Ctrl+滚轮缩放）</option>
                </select>
              </label>

              <label
                style={{
                  display: "flex",
                  alignItems: "center",
                  gap: 8,
                  fontSize: 12.5,
                  paddingTop: 18,
                  cursor: "pointer",
                }}
              >
                <input
                  type="checkbox"
                  checked={settings.recursiveScan}
                  onChange={(e) => onChange({ ...settings, recursiveScan: e.target.checked })}
                />
                递归扫描子目录
              </label>
            </div>
          </div>

          <div className="panel-card">
            <div style={{ fontWeight: 600, fontSize: 13 }}>自定义背景壁纸</div>
            <div style={{ display: "flex", gap: 8 }}>
              <button className="btn" onClick={pickBgImage}>
                <ImageIcon size={14} />
                选择背景图片
              </button>
              {settings.bgImagePath && (
                <button
                  className="btn btn-ghost"
                  onClick={() => onChange({ ...settings, bgImagePath: "" })}
                >
                  清除背景
                </button>
              )}
            </div>
            {settings.bgImagePath && (
              <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12, fontSize: 12 }}>
                <label style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                  背景透明度 ({Math.round(settings.bgOpacity * 100)}%)
                  <input
                    type="range"
                    min={0.05}
                    max={0.6}
                    step={0.05}
                    value={settings.bgOpacity}
                    onChange={(e) => onChange({ ...settings, bgOpacity: Number(e.target.value) })}
                  />
                </label>
                <label style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                  背景模糊 ({settings.bgBlur}px)
                  <input
                    type="range"
                    min={0}
                    max={24}
                    step={1}
                    value={settings.bgBlur}
                    onChange={(e) => onChange({ ...settings, bgBlur: Number(e.target.value) })}
                  />
                </label>
              </div>
            )}
          </div>

          <div className="panel-card">
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
              <span style={{ fontWeight: 600, fontSize: 13 }}>缩略图与 PSD 持久化磁盘缓存</span>
              <button className="btn btn-ghost btn-icon" onClick={loadStats} title="刷新统计">
                <RefreshCw size={14} />
              </button>
            </div>
            {cacheStats ? (
              <div className="meta-table" style={{ fontSize: 12 }}>
                <div className="meta-row">
                  <span className="k">缓存文件数</span>
                  <span className="v">{cacheStats.fileCount} 个</span>
                </div>
                <div className="meta-row">
                  <span className="k">已占用空间</span>
                  <span className="v">
                    {formatBytes(cacheStats.sizeBytes)} / {formatBytes(cacheStats.maxSizeBytes)}
                  </span>
                </div>
                <div className="meta-row">
                  <span className="k">缓存目录</span>
                  <span className="v">{cacheStats.cacheDir}</span>
                </div>
              </div>
            ) : (
              <div style={{ fontSize: 12, color: "var(--text-muted)" }}>正在统计...</div>
            )}
            <button
              className="btn btn-danger"
              disabled={clearing}
              onClick={handleClearCache}
              style={{ alignSelf: "flex-start" }}
            >
              <Trash2 size={14} />
              {clearing ? "正在清理..." : "一键清空磁盘缓存"}
            </button>
          </div>
        </div>

        <div className="modal-footer">
          <button className="btn btn-primary" onClick={onClose}>
            完成
          </button>
        </div>
      </div>
    </div>
  );
};

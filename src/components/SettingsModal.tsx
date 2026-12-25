import React, { useCallback, useEffect, useState } from "react";
import {
  X,
  Trash2,
  Image as ImageIcon,
  RefreshCw,
  FileCheck2,
  ExternalLink,
  CheckCircle2,
  AlertCircle,
  Download,
} from "lucide-react";
import { AppSettings, CacheStats, Density, FileAssociationState, UpdateInfo } from "../types";
import { api } from "../api";
import { formatBytes } from "../utils/format";

interface SettingsModalProps {
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  onCacheCleared: () => void;
  onNotify?: (msg: string) => void;
  onUpdateFound?: (info: UpdateInfo) => void;
  onClose: () => void;
}

const COMMON_IMAGE_EXTS = ["jpg", "jpeg", "png", "webp", "gif", "bmp"];

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  onChange,
  onCacheCleared,
  onNotify,
  onUpdateFound,
  onClose,
}) => {
  const [cacheStats, setCacheStats] = useState<CacheStats | null>(null);
  const [clearing, setClearing] = useState(false);

  const [appVersion, setAppVersion] = useState<string>("");
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateCheckMsg, setUpdateCheckMsg] = useState<string | null>(null);

  const [assocState, setAssocState] = useState<FileAssociationState | null>(null);
  const [selectedExts, setSelectedExts] = useState<Set<string>>(() => new Set());
  const [assocInitialized, setAssocInitialized] = useState(false);
  const [applyingAssoc, setApplyingAssoc] = useState(false);
  const [assocFeedback, setAssocFeedback] = useState<{
    kind: "ok" | "warn" | "error";
    text: string;
  } | null>(null);

  const loadStats = () => {
    api.getCacheStats().then(setCacheStats).catch(() => null);
  };

  const loadAssociations = useCallback((syncSelection = false) => {
    api
      .getFileAssociations()
      .then((st) => {
        setAssocState(st);
        if (syncSelection) {
          const active = st.items
            .filter((i) => i.isDefault || i.isRegistered)
            .map((i) => i.extension);
          setSelectedExts(new Set(active));
          setAssocInitialized(true);
        }
      })
      .catch(() => null);
  }, []);

  useEffect(() => {
    loadStats();
    loadAssociations(true);
    api.getAppVersion().then(setAppVersion).catch(() => null);
  }, [loadAssociations]);

  const handleManualCheckUpdate = async () => {
    setCheckingUpdate(true);
    setUpdateCheckMsg(null);
    try {
      const info = await api.checkForUpdates();
      if (info.hasUpdate) {
        setUpdateCheckMsg(`发现新版本 v${info.latestVersion}`);
        onUpdateFound?.(info);
      } else {
        const msg = `当前已是最新版本 (v${info.currentVersion})`;
        setUpdateCheckMsg(msg);
        onNotify?.(msg);
      }
    } catch (e) {
      const msg = String(e);
      setUpdateCheckMsg(msg);
      onNotify?.(msg);
    } finally {
      setCheckingUpdate(false);
    }
  };

  // Auto-refresh OS association status when user returns from Windows System Default Apps
  useEffect(() => {
    const onFocus = () => loadAssociations(false);
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [loadAssociations]);

  const toggleExt = (ext: string) => {
    setSelectedExts((prev) => {
      const next = new Set(prev);
      if (next.has(ext)) next.delete(ext);
      else next.add(ext);
      return next;
    });
  };

  const handleApplyAssociations = async () => {
    setApplyingAssoc(true);
    setAssocFeedback(null);
    try {
      const res = await api.applyFileAssociations(Array.from(selectedExts));
      setAssocState(res.state);
      const kind = res.needsSystemConfirmExtensions.length > 0 ? "warn" : "ok";
      setAssocFeedback({ kind, text: res.message });
      onNotify?.(res.message);
    } catch (e) {
      const text = `设置默认关联失败: ${String(e)}`;
      setAssocFeedback({ kind: "error", text });
      onNotify?.(text);
    } finally {
      setApplyingAssoc(false);
    }
  };

  const handleOpenSystemDefaults = async () => {
    try {
      await api.openSystemDefaultApps();
    } catch (e) {
      setAssocFeedback({ kind: "error", text: String(e) });
    }
  };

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

  const allExts = assocState?.items.map((i) => i.extension) ?? [];
  const defaultCount = assocState?.items.filter((i) => i.isDefault).length ?? 0;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-panel" style={{ maxWidth: 620 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h3 style={{ fontSize: 15.5, fontWeight: 700 }}>应用设置</h3>
          <button className="btn btn-ghost btn-icon" onClick={onClose}>
            <X size={16} />
          </button>
        </div>

        <div className="modal-body">
          {/* Default File Associations */}
          <div className="panel-card">
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
              <div style={{ display: "flex", alignItems: "center", gap: 7 }}>
                <FileCheck2 size={15} color="var(--accent-hover)" />
                <span style={{ fontWeight: 600, fontSize: 13 }}>默认打开方式（文件后缀关联）</span>
                {assocState && (
                  <span className="badge">
                    当前已默认 {defaultCount} / {assocState.items.length}
                  </span>
                )}
              </div>
              <button
                className="btn btn-ghost btn-icon"
                onClick={() => loadAssociations(false)}
                title="重新检测系统默认关联状态"
              >
                <RefreshCw size={14} />
              </button>
            </div>

            <div style={{ fontSize: 12, color: "var(--text-secondary)", lineHeight: 1.5 }}>
              {assocState?.platform === "linux"
                ? "勾选后点击「应用默认关联」，双击对应后缀图片将直接弹出大图查看，并同步注册 Linux 桌面缩略图器（~/.local/share/thumbnailers/prismview.thumbnailer，支持 GNOME / XFCE / Cinnamon / MATE 等文件管理器）。"
                : assocState?.platform === "macos"
                ? "在访达中按下方提示将 PrismView 设为默认打开方式后，双击对应后缀图片将直接弹出大图查看（macOS 访达原生支持常见图片与 PSD 缩略图预览）。"
                : "勾选后点击「应用默认关联」，双击对应后缀图片将直接弹出大图查看，并同步为所选全部格式启用 Windows 资源管理器缩略图预览。"}
            </div>

            {assocState ? (
              <>
                {assocState.supported && (
                  <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
                    <button
                      className="chip"
                      onClick={() => setSelectedExts(new Set(allExts))}
                    >
                      全选
                    </button>
                    <button
                      className="chip"
                      onClick={() => setSelectedExts(new Set(COMMON_IMAGE_EXTS))}
                    >
                      常用图片
                    </button>
                    <button
                      className="chip"
                      onClick={() => setSelectedExts(new Set(["psd"]))}
                    >
                      仅 PSD
                    </button>
                    <button
                      className="chip"
                      onClick={() => setSelectedExts(new Set())}
                    >
                      全不选
                    </button>
                  </div>
                )}

                <div
                  style={{
                    display: "grid",
                    gridTemplateColumns: "repeat(3, minmax(0, 1fr))",
                    gap: 8,
                  }}
                >
                  {assocState.items.map((item) => {
                    const checked = assocInitialized ? selectedExts.has(item.extension) : item.isDefault;
                    return (
                      <label
                        key={item.extension}
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          gap: 6,
                          padding: "7px 9px",
                          borderRadius: "var(--radius-sm)",
                          border: `1px solid ${
                            checked ? "rgba(99, 102, 241, 0.55)" : "var(--border-subtle)"
                          }`,
                          background: checked ? "var(--accent-soft)" : "var(--bg-elevated)",
                          cursor: assocState.supported ? "pointer" : "default",
                          fontSize: 12,
                        }}
                        title={
                          item.currentHandler
                            ? `${item.label}（当前系统关联：${item.currentHandler}）`
                            : item.label
                        }
                      >
                        <span style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 600 }}>
                          {assocState.supported && (
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={() => toggleExt(item.extension)}
                            />
                          )}
                          .{item.extension.toUpperCase()}
                        </span>
                        {item.isDefault ? (
                          <span
                            style={{
                              fontSize: 10.5,
                              color: "var(--emerald)",
                              fontWeight: 600,
                              whiteSpace: "nowrap",
                            }}
                          >
                            已默认
                          </span>
                        ) : item.needsSystemConfirm ? (
                          <span
                            style={{
                              fontSize: 10.5,
                              color: "var(--amber)",
                              fontWeight: 600,
                              whiteSpace: "nowrap",
                            }}
                          >
                            待确认
                          </span>
                        ) : (
                          <span
                            style={{
                              fontSize: 10.5,
                              color: "var(--text-muted)",
                              whiteSpace: "nowrap",
                            }}
                          >
                            未关联
                          </span>
                        )}
                      </label>
                    );
                  })}
                </div>

                {assocState.message && (
                  <div
                    style={{
                      fontSize: 12,
                      color: "var(--text-secondary)",
                      background: "var(--bg-hover)",
                      padding: "8px 10px",
                      borderRadius: "var(--radius-sm)",
                      lineHeight: 1.5,
                    }}
                  >
                    {assocState.message}
                  </div>
                )}

                {assocFeedback && (
                  <div
                    style={{
                      display: "flex",
                      alignItems: "flex-start",
                      gap: 7,
                      fontSize: 12,
                      lineHeight: 1.5,
                      padding: "8px 10px",
                      borderRadius: "var(--radius-sm)",
                      background:
                        assocFeedback.kind === "ok"
                          ? "rgba(16, 185, 129, 0.14)"
                          : assocFeedback.kind === "warn"
                          ? "rgba(245, 158, 11, 0.14)"
                          : "rgba(239, 68, 68, 0.14)",
                      color:
                        assocFeedback.kind === "ok"
                          ? "#34d399"
                          : assocFeedback.kind === "warn"
                          ? "#fbbf24"
                          : "#f87171",
                    }}
                  >
                    {assocFeedback.kind === "ok" ? (
                      <CheckCircle2 size={15} style={{ flexShrink: 0, marginTop: 2 }} />
                    ) : (
                      <AlertCircle size={15} style={{ flexShrink: 0, marginTop: 2 }} />
                    )}
                    <span>{assocFeedback.text}</span>
                  </div>
                )}

                <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
                  {assocState.supported && (
                    <button
                      className="btn btn-primary"
                      disabled={applyingAssoc}
                      onClick={handleApplyAssociations}
                    >
                      <FileCheck2 size={14} />
                      {applyingAssoc ? "正在写入关联..." : "应用默认关联"}
                    </button>
                  )}
                  {assocState.canOpenSystemSettings && (
                    <button className="btn" onClick={handleOpenSystemDefaults}>
                      <ExternalLink size={14} />
                      打开系统默认应用
                    </button>
                  )}
                </div>
              </>
            ) : (
              <div style={{ fontSize: 12, color: "var(--text-muted)" }}>
                正在检测系统默认关联...
              </div>
            )}
          </div>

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

          <div className="panel-card">
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
              <div style={{ display: "flex", alignItems: "center", gap: 7 }}>
                <Download size={15} color="var(--accent-hover)" />
                <span style={{ fontWeight: 600, fontSize: 13 }}>软件版本与自动更新</span>
                {appVersion && <span className="badge">v{appVersion}</span>}
              </div>
              <button
                className="btn btn-primary"
                disabled={checkingUpdate}
                onClick={handleManualCheckUpdate}
              >
                <RefreshCw size={13} />
                {checkingUpdate ? "正在检查..." : "立即检查更新"}
              </button>
            </div>
            <label
              style={{
                display: "flex",
                alignItems: "center",
                gap: 8,
                fontSize: 12.5,
                cursor: "pointer",
              }}
            >
              <input
                type="checkbox"
                checked={settings.autoCheckUpdates}
                onChange={(e) => onChange({ ...settings, autoCheckUpdates: e.target.checked })}
              />
              启动时自动检测 GitHub 新版本并弹窗提醒
            </label>
            {updateCheckMsg && (
              <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>{updateCheckMsg}</div>
            )}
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

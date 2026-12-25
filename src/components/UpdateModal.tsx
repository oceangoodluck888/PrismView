import React, { useEffect, useState } from "react";
import {
  X,
  Download,
  ExternalLink,
  Sparkles,
  AlertCircle,
  CheckCircle2,
  Loader2,
} from "lucide-react";
import { UpdateInfo, UpdateProgressEvent } from "../types";
import { api } from "../api";
import { formatBytes } from "../utils/format";

interface UpdateModalProps {
  info: UpdateInfo;
  onSkipVersion: (version: string) => void;
  onClose: () => void;
}

export const UpdateModal: React.FC<UpdateModalProps> = ({
  info,
  onSkipVersion,
  onClose,
}) => {
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<UpdateProgressEvent | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    api
      .onUpdateProgress((ev) => {
        if (!disposed) setProgress(ev);
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const handleInstall = async () => {
    if (!info.assetUrl || !info.assetName) {
      api.openReleaseUrl(info.releaseUrl).catch(() => null);
      return;
    }
    setBusy(true);
    setError(null);
    setProgress({
      stage: "downloading",
      downloadedBytes: 0,
      totalBytes: info.assetSize,
      percent: 0,
      speedBps: 0,
      message: "正在准备下载更新...",
    });
    try {
      await api.downloadAndInstallUpdate(
        info.assetUrl,
        info.assetName,
        info.assetSize
      );
    } catch (e) {
      const msg = String(e);
      if (!msg.includes("已取消")) {
        setError(msg);
      }
      setBusy(false);
    }
  };

  const handleCancelDownload = () => {
    api.cancelUpdateDownload().catch(() => null);
  };

  const handleClose = () => {
    if (busy && progress?.stage === "downloading") {
      handleCancelDownload();
    }
    onClose();
  };

  const publishedDate = info.publishedAt
    ? new Date(info.publishedAt).toLocaleDateString()
    : null;

  const isDone = progress?.stage === "done";
  const isInstalling = progress?.stage === "installing" || progress?.stage === "verifying";

  return (
    <div className="modal-backdrop" onClick={busy ? undefined : handleClose}>
      <div
        className="modal-panel"
        style={{ maxWidth: 560 }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-header">
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Sparkles size={17} color="var(--accent-hover)" />
            <h3 style={{ fontSize: 15.5, fontWeight: 700 }}>
              发现新版本 {info.releaseName || `v${info.latestVersion}`}
            </h3>
          </div>
          <button
            className="btn btn-ghost btn-icon"
            onClick={handleClose}
            disabled={isInstalling}
            title="关闭"
          >
            <X size={16} />
          </button>
        </div>

        <div className="modal-body" style={{ gap: 12 }}>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              flexWrap: "wrap",
              gap: 8,
              padding: "10px 12px",
              borderRadius: "var(--radius-sm)",
              background: "var(--accent-soft)",
              border: "1px solid rgba(99, 102, 241, 0.3)",
              fontSize: 12.5,
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <span className="badge">当前 v{info.currentVersion}</span>
              <span style={{ color: "var(--text-muted)" }}>→</span>
              <span
                className="badge"
                style={{ background: "var(--accent)", color: "#fff", fontWeight: 600 }}
              >
                最新 v{info.latestVersion}
              </span>
              {publishedDate && (
                <span style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                  发布于 {publishedDate}
                </span>
              )}
            </div>
            {info.assetName && (
              <span
                style={{
                  fontSize: 11.5,
                  color: "var(--text-secondary)",
                  fontVariantNumeric: "tabular-nums",
                }}
              >
                {info.assetName}
                {info.assetSize ? ` · ${formatBytes(info.assetSize)}` : ""}
              </span>
            )}
          </div>

          <div className="panel-card" style={{ gap: 6 }}>
            <div style={{ fontWeight: 600, fontSize: 12.5, color: "var(--text-secondary)" }}>
              更新说明
            </div>
            <div
              style={{
                maxHeight: 220,
                overflowY: "auto",
                fontSize: 12.5,
                lineHeight: 1.65,
                color: "var(--text-primary)",
                whiteSpace: "pre-wrap",
                wordBreak: "break-word",
                padding: "8px 10px",
                borderRadius: "var(--radius-sm)",
                background: "var(--bg-base)",
                border: "1px solid var(--border-subtle)",
              }}
            >
              {info.releaseNotes.trim() || "包含性能优化与问题修复，建议升级到最新版本。"}
            </div>
          </div>

          {progress && (
            <div
              style={{
                display: "flex",
                flexDirection: "column",
                gap: 7,
                padding: "10px 12px",
                borderRadius: "var(--radius-sm)",
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
              }}
            >
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  fontSize: 12,
                }}
              >
                <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  {isDone ? (
                    <CheckCircle2 size={14} color="var(--emerald)" />
                  ) : (
                    <Loader2 size={14} className="spin" color="var(--accent-hover)" />
                  )}
                  {progress.message}
                </span>
                <span style={{ fontVariantNumeric: "tabular-nums", color: "var(--text-secondary)" }}>
                  {progress.totalBytes
                    ? `${Math.round(progress.percent)}%`
                    : formatBytes(progress.downloadedBytes)}
                </span>
              </div>

              <div
                style={{
                  width: "100%",
                  height: 7,
                  borderRadius: 999,
                  background: "var(--bg-hover)",
                  overflow: "hidden",
                }}
              >
                <div
                  style={{
                    height: "100%",
                    width: `${isDone || isInstalling ? 100 : Math.max(2, progress.percent)}%`,
                    background: isDone
                      ? "var(--emerald)"
                      : "linear-gradient(90deg, var(--accent), #ec4899)",
                    transition: "width 0.12s linear",
                  }}
                />
              </div>

              {progress.stage === "downloading" && (
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    fontSize: 11.5,
                    color: "var(--text-muted)",
                    fontVariantNumeric: "tabular-nums",
                  }}
                >
                  <span>
                    {formatBytes(progress.downloadedBytes)}
                    {progress.totalBytes ? ` / ${formatBytes(progress.totalBytes)}` : ""}
                  </span>
                  <span>
                    {progress.speedBps > 0 ? `${formatBytes(progress.speedBps)}/s` : "测速中..."}
                  </span>
                </div>
              )}
            </div>
          )}

          {error && (
            <div
              style={{
                display: "flex",
                alignItems: "flex-start",
                gap: 7,
                padding: "8px 10px",
                borderRadius: "var(--radius-sm)",
                background: "rgba(239, 68, 68, 0.14)",
                color: "#f87171",
                fontSize: 12,
                lineHeight: 1.5,
              }}
            >
              <AlertCircle size={15} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>{error}</span>
            </div>
          )}
        </div>

        <div
          className="modal-footer"
          style={{ justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}
        >
          <div style={{ display: "flex", gap: 6 }}>
            {!busy && (
              <button
                className="btn btn-ghost"
                onClick={() => {
                  onSkipVersion(info.latestVersion);
                  onClose();
                }}
              >
                跳过此版本
              </button>
            )}
            <button
              className="btn btn-ghost"
              onClick={() => api.openReleaseUrl(info.releaseUrl).catch(() => null)}
            >
              <ExternalLink size={13} />
              GitHub 下载页
            </button>
          </div>

          <div style={{ display: "flex", gap: 8 }}>
            {busy && progress?.stage === "downloading" ? (
              <button className="btn btn-danger" onClick={handleCancelDownload}>
                取消下载
              </button>
            ) : (
              <button className="btn" onClick={handleClose} disabled={isInstalling}>
                稍后提醒
              </button>
            )}
            <button
              className="btn btn-primary"
              disabled={busy}
              onClick={handleInstall}
            >
              <Download size={14} />
              {busy
                ? isInstalling
                  ? "正在安装..."
                  : "下载中..."
                : info.canAutoInstall
                ? "立即下载并安装"
                : "前往下载页面"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};

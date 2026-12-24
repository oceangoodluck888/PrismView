import React, { useEffect, useState } from "react";
import {
  FolderPlus,
  RefreshCw,
  Trash2,
  Search,
  Image as ImageIcon,
  Sparkles,
  Square,
  X,
} from "lucide-react";
import { ImageItem, VisualIndexState, VisualSearchResult } from "../types";
import { api, thumbUrl } from "../api";
import { formatBytes, formatDimensions } from "../utils/format";

const QUICK_STYLE_TAGS = [
  "暗黑夜景",
  "赛博朋克霓虹",
  "日系清新",
  "暖色调夕阳",
  "冷色调科技",
  "黑白线稿",
  "极简留白",
  "高饱和鲜艳",
  "复古低饱和",
  "绿色森林",
  "蓝色海洋天空",
  "粉色樱花",
];

interface VisualSearchViewProps {
  currentRoot: string | null;
  pendingImageQuery: string | null;
  onConsumePendingImageQuery: () => void;
  cacheVersion: number;
  onFocusItem?: (item: ImageItem) => void;
  onOpenLightbox: (items: ImageItem[], index: number) => void;
  onNotify: (msg: string) => void;
}

export const VisualSearchView: React.FC<VisualSearchViewProps> = ({
  currentRoot,
  pendingImageQuery,
  onConsumePendingImageQuery,
  cacheVersion,
  onFocusItem,
  onOpenLightbox,
  onNotify,
}) => {
  const [state, setState] = useState<VisualIndexState | null>(null);
  const [textQuery, setTextQuery] = useState("");
  const [refImagePath, setRefImagePath] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const [result, setResult] = useState<VisualSearchResult | null>(null);
  const [queuedSearch, setQueuedSearch] = useState<
    { mode: "image"; value: string } | { mode: "text"; value: string } | null
  >(null);

  const reloadState = async () => {
    const s = await api.visualGetState();
    setState(s);
    return s;
  };

  useEffect(() => {
    let disposed = false;
    reloadState();
    let unlisten: (() => void) | null = null;
    api.onVisualProgress((prog) => {
      if (disposed) return;
      setState((prev) => (prev ? { ...prev, progress: prog } : prev));
      if (prog.state === "ready" || prog.state === "idle") {
        reloadState();
      }
    }).then((fn) => {
      if (disposed) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const ensureIndexReadyOrQueue = async (
    task: { mode: "image"; value: string } | { mode: "text"; value: string }
  ): Promise<boolean> => {
    let cur = await reloadState();
    if (cur.progress.state === "indexing") {
      setQueuedSearch(task);
      onNotify("索引正在构建中，完成后将自动展示搜索结果");
      return false;
    }

    const enabledScopes = cur.scopes.filter((s) => s.enabled);
    if (cur.totalIndexed === 0) {
      if (enabledScopes.length === 0) {
        if (currentRoot) {
          cur = await api.visualAddScopes([currentRoot]);
          setState(cur);
        } else {
          onNotify("请先在左侧打开图片目录，或点击右上角“添加检索范围”");
          return false;
        }
      }
      setQueuedSearch(task);
      const next = await api.visualRefreshIndex();
      setState(next);
      onNotify("正在为当前目录自动建立视觉索引，完成后将自动执行搜索...");
      return false;
    }
    return true;
  };

  const executeImageSearch = async (path: string) => {
    setRefImagePath(path);
    setSearching(true);
    try {
      const res = await api.visualSearchByImage(path, 60);
      setResult(res);
      if (res.matches.length === 0) {
        onNotify("当前启用的索引目录中没有可匹配的图片，请检查范围勾选或点击刷新索引");
      }
    } catch (e) {
      onNotify(`以图搜图失败: ${String(e)}`);
    } finally {
      setSearching(false);
    }
  };

  const runImageSearch = async (path: string) => {
    setRefImagePath(path);
    const ready = await ensureIndexReadyOrQueue({ mode: "image", value: path });
    if (!ready) return;
    await executeImageSearch(path);
  };

  useEffect(() => {
    if (pendingImageQuery) {
      runImageSearch(pendingImageQuery);
      onConsumePendingImageQuery();
    }
  }, [pendingImageQuery]);

  const executeTextSearch = async (q: string) => {
    setSearching(true);
    try {
      const res = await api.visualSearchByText(q, 60);
      setResult(res);
      if (res.matches.length === 0) {
        onNotify("未找到匹配项（离线搜图支持文件名/路径词及色彩、明暗、构图、风格标签）");
      }
    } catch (e) {
      onNotify(`风格搜图失败: ${String(e)}`);
    } finally {
      setSearching(false);
    }
  };

  const runTextSearch = async (qOverride?: string) => {
    const q = (qOverride ?? textQuery).trim();
    if (!q) return;
    setTextQuery(q);
    const ready = await ensureIndexReadyOrQueue({ mode: "text", value: q });
    if (!ready) return;
    await executeTextSearch(q);
  };

  // Automatically execute queued search right after indexing finishes
  useEffect(() => {
    if (!queuedSearch || !state) return;
    if (state.progress.state === "ready" && state.totalIndexed > 0) {
      const task = queuedSearch;
      setQueuedSearch(null);
      if (task.mode === "image") {
        executeImageSearch(task.value);
      } else {
        executeTextSearch(task.value);
      }
    }
  }, [state?.progress.state, state?.totalIndexed, queuedSearch]);

  const addScopes = async () => {
    const picked = await api.pickFolders();
    if (picked.length === 0) return;
    const s = await api.visualAddScopes(picked);
    setState(s);
    const next = await api.visualRefreshIndex();
    setState(next);
    onNotify("已添加检索目录并自动开始构建索引");
  };

  const addCurrentScope = async () => {
    if (!currentRoot) return;
    const s = await api.visualAddScopes([currentRoot]);
    setState(s);
    const next = await api.visualRefreshIndex();
    setState(next);
    onNotify("已加入当前目录并自动开始构建索引");
  };

  const pickRefAndSearch = async () => {
    const file = await api.pickImageFile();
    if (file) runImageSearch(file);
  };

  const isIndexing = state?.progress.state === "indexing";
  const pct =
    state && state.progress.total > 0
      ? Math.round((state.progress.processed / state.progress.total) * 100)
      : 0;

  return (
    <div className="page-scroll">
      <div className="panel-card">
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 10 }}>
          <div>
            <h2 style={{ fontSize: 17, fontWeight: 700 }}>本地视觉与中文风格搜图</h2>
            <p style={{ fontSize: 12.5, color: "var(--text-secondary)", marginTop: 2 }}>
              纯 Rust 本地 64 维色彩空间 + 纹理梯度特征索引，无需下载大模型，离线秒级检索
            </p>
          </div>
          <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
            {currentRoot && !state?.scopes.some((s) => s.path.toLowerCase() === currentRoot.toLowerCase()) && (
              <button className="btn" onClick={addCurrentScope}>
                加入当前目录
              </button>
            )}
            <button className="btn" onClick={addScopes}>
              <FolderPlus size={14} />
              添加检索范围
            </button>
            {isIndexing ? (
              <button className="btn btn-danger" onClick={() => api.visualCancelIndex()}>
                <Square size={14} />
                取消索引
              </button>
            ) : (
              <button className="btn btn-primary" onClick={() => api.visualRefreshIndex().then(setState)}>
                <RefreshCw size={14} />
                构建 / 刷新索引
              </button>
            )}
            <button
              className="btn btn-ghost"
              onClick={() => api.visualClearIndex().then((s) => { setState(s); setResult(null); })}
            >
              <Trash2 size={14} />
              清空索引
            </button>
          </div>
        </div>

        {state && (
          <>
            <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
              {state.scopes.length === 0 ? (
                <div style={{ fontSize: 12.5, color: "var(--text-muted)" }}>
                  尚未添加任何检索范围目录，点击右上角添加目录并刷新索引。
                </div>
              ) : (
                state.scopes.map((scope) => (
                  <div
                    key={scope.id}
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      padding: "6px 10px",
                      borderRadius: 8,
                      background: "var(--bg-hover)",
                      fontSize: 12.5,
                    }}
                  >
                    <label style={{ display: "flex", alignItems: "center", gap: 8, cursor: "pointer" }}>
                      <input
                        type="checkbox"
                        checked={scope.enabled}
                        onChange={(e) =>
                          api.visualToggleScope(scope.id, e.target.checked).then(setState)
                        }
                      />
                      <span>{scope.path}</span>
                    </label>
                    <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                      <span className="badge">已索引 {scope.indexedCount} 张</span>
                      <button
                        className="btn btn-ghost btn-icon"
                        onClick={() => api.visualRemoveScope(scope.id).then(setState)}
                      >
                        <X size={14} />
                      </button>
                    </div>
                  </div>
                ))
              )}
            </div>

            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", fontSize: 12, color: "var(--text-secondary)" }}>
              <span>
                状态：{state.progress.message} · 索引库总计 <b>{state.totalIndexed}</b> 张
              </span>
              {isIndexing && <span>{pct}%</span>}
            </div>
            {isIndexing && (
              <div style={{ height: 6, borderRadius: 999, background: "var(--bg-hover)", overflow: "hidden" }}>
                <div
                  style={{
                    height: "100%",
                    width: `${Math.max(4, pct)}%`,
                    background: "var(--accent)",
                    transition: "width 0.15s ease",
                  }}
                />
              </div>
            )}
          </>
        )}
      </div>

      <div className="panel-card">
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          <div className="search-box" style={{ maxWidth: "none" }}>
            <Sparkles size={15} />
            <input
              className="input"
              placeholder="输入中文画面风格描述，例如：赛博朋克霓虹、暖色调夕阳、黑白线稿、极简留白..."
              value={textQuery}
              onChange={(e) => setTextQuery(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && runTextSearch()}
            />
          </div>
          <button className="btn btn-primary" disabled={searching} onClick={() => runTextSearch()}>
            <Search size={14} />
            风格文字搜图
          </button>
          <button className="btn" disabled={searching} onClick={pickRefAndSearch}>
            <ImageIcon size={14} />
            选择外部参考图搜相似
          </button>
        </div>

        <div className="chip-group">
          {QUICK_STYLE_TAGS.map((tag) => (
            <button key={tag} className="chip" onClick={() => runTextSearch(tag)}>
              {tag}
            </button>
          ))}
        </div>

        {refImagePath && result?.mode === "image" && (
          <div style={{ display: "flex", alignItems: "center", gap: 10, fontSize: 12.5, color: "var(--text-secondary)" }}>
            <img
              src={thumbUrl(refImagePath, 120, cacheVersion)}
              alt=""
              style={{ width: 44, height: 34, borderRadius: 6, objectFit: "cover" }}
            />
            <span>当前参考图：{refImagePath}</span>
          </div>
        )}
      </div>

      {result && (
        <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          <div style={{ fontSize: 13, color: "var(--text-secondary)" }}>
            找到 <b>{result.matches.length}</b> 张匹配图片（耗时 {result.elapsedMs}ms）
          </div>
          <div
            className="grid-row"
            style={{ gridTemplateColumns: "repeat(auto-fill, minmax(205px, 1fr))" }}
          >
            {result.matches.map((m, idx) => (
              <div
                key={m.item.path}
                className="img-card"
                onMouseEnter={() => onFocusItem?.(m.item)}
                onClick={() => {
                  onFocusItem?.(m.item);
                  onOpenLightbox(
                    result.matches.map((x) => x.item),
                    idx
                  );
                }}
              >
                <div className="thumb-wrap">
                  <img
                    src={thumbUrl(m.item.path, 360, cacheVersion)}
                    alt={m.item.name}
                    loading="lazy"
                  />
                  <span className="ext-badge" style={{ background: "rgba(99,102,241,0.88)", color: "#fff" }}>
                    匹配 {m.score.toFixed(0)}%
                  </span>
                </div>
                <div className="card-meta">
                  <div className="card-name" title={m.item.name}>
                    {m.item.name}
                  </div>
                  <div className="card-sub">
                    <span>{formatDimensions(m.item.width, m.item.height)}</span>
                    <span>{formatBytes(m.item.sizeBytes)}</span>
                  </div>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
};

import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  FolderOpen,
  RefreshCw,
  Square,
  Copy,
  FolderInput,
  Edit3,
  Trash2,
  X,
  CheckSquare,
  Layers,
} from "lucide-react";
import {
  ActiveTab,
  AppSettings,
  FileOpResult,
  FilterState,
  ImageItem,
  UpdateInfo,
  ViewMode,
} from "./types";
import { api, rawImageUrl } from "./api";
import { DEFAULT_FILTER, filterAndSortImages } from "./utils/filter";
import { Sidebar } from "./components/Sidebar";
import { FilterBar } from "./components/FilterBar";
import { VirtualGallery } from "./components/VirtualGallery";
import { InspectorPanel } from "./components/InspectorPanel";
import { LightboxViewer } from "./components/LightboxViewer";
import { FavoritesView } from "./components/FavoritesView";
import { DuplicatesView } from "./components/DuplicatesView";
import { VisualSearchView } from "./components/VisualSearchView";
import { BatchRenameModal } from "./components/BatchRenameModal";
import { SettingsModal } from "./components/SettingsModal";
import { UpdateModal } from "./components/UpdateModal";
import { StatusBar } from "./components/StatusBar";

const DEFAULT_SETTINGS: AppSettings = {
  theme: "dark",
  density: "comfortable",
  wheelMode: "zoom",
  bgImagePath: "",
  bgOpacity: 0.22,
  bgBlur: 8,
  recursiveScan: true,
  autoCheckUpdates: true,
};

function loadJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}

function loadArray<T>(key: string): T[] {
  try {
    const raw = localStorage.getItem(key);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export default function App() {
  const [activeTab, setActiveTab] = useState<ActiveTab>("library");
  const [viewMode, setViewMode] = useState<ViewMode>("grid");
  const [settings, setSettings] = useState<AppSettings>(() =>
    loadJson("imagetools_settings_v1", DEFAULT_SETTINGS)
  );
  const [favorites, setFavorites] = useState<string[]>(() =>
    loadArray<string>("imagetools_favorites_v1")
  );
  const [recentFolders, setRecentFolders] = useState<string[]>(() =>
    loadArray<string>("imagetools_recent_v1")
  );

  const [rootPath, setRootPath] = useState<string | null>(null);
  const [images, setImages] = useState<ImageItem[]>([]);
  const [scanning, setScanning] = useState(false);
  const [scanElapsedMs, setScanElapsedMs] = useState<number | null>(null);
  const activeScanIdRef = useRef<number>(0);
  const pendingOpenImageRef = useRef<string | null>(null);
  const listenersReadyRef = useRef<Promise<void>>(Promise.resolve());

  const [filter, setFilter] = useState<FilterState>(DEFAULT_FILTER);
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(new Set());
  const [activePath, setActivePath] = useState<string | null>(null);
  const [focusedExternalItem, setFocusedExternalItem] = useState<ImageItem | null>(null);
  const lastClickedIndexRef = useRef<number | null>(null);

  const [lightboxState, setLightboxState] = useState<{
    items: ImageItem[];
    index: number;
  } | null>(null);

  const [showBatchRename, setShowBatchRename] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [pendingUpdate, setPendingUpdate] = useState<UpdateInfo | null>(null);
  const [pendingVisualQuery, setPendingVisualQuery] = useState<string | null>(null);
  const [cacheVersion, setCacheVersion] = useState(1);
  const [toast, setToast] = useState<string | null>(null);

  const requestedMetaRef = useRef<Set<string>>(new Set());
  const autoUpdateCheckedRef = useRef(false);

  const notify = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 3200);
    return () => clearTimeout(t);
  }, [toast]);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", settings.theme);
    localStorage.setItem("imagetools_settings_v1", JSON.stringify(settings));
  }, [settings]);

  useEffect(() => {
    localStorage.setItem("imagetools_favorites_v1", JSON.stringify(favorites));
  }, [favorites]);

  useEffect(() => {
    localStorage.setItem("imagetools_recent_v1", JSON.stringify(recentFolders));
  }, [recentFolders]);

  // Silent startup update check (2.5s delay so startup & direct file opening stay instantaneous)
  useEffect(() => {
    if (!settings.autoCheckUpdates || autoUpdateCheckedRef.current) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      if (cancelled || autoUpdateCheckedRef.current) return;
      autoUpdateCheckedRef.current = true;
      api
        .checkForUpdates()
        .then((info) => {
          if (cancelled || !info.hasUpdate) return;
          const skipped = localStorage.getItem("imagetools_skipped_update_v1");
          if (skipped && skipped === info.latestVersion) return;
          setPendingUpdate(info);
        })
        .catch(() => {
          // Offline / rate-limited: fail silently on background startup check
        });
    }, 2500);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [settings.autoCheckUpdates]);

  const favoritesSet = useMemo(() => new Set(favorites), [favorites]);

  const openPath = useCallback(
    async (targetPath: string, options?: { isDirectFileOpen?: boolean }) => {
      const nextScanId = activeScanIdRef.current + 1;
      activeScanIdRef.current = nextScanId;
      try {
        setActiveTab("library");
        setImages([]);
        setSelectedPaths(new Set());
        setActivePath(null);
        setScanElapsedMs(null);
        requestedMetaRef.current.clear();
        setScanning(true);

        // Ensure scan:batch / scan:done listeners are fully registered before launching Rust scan
        await listenersReadyRef.current;
        if (activeScanIdRef.current !== nextScanId) return;

        // If opening a single image file (e.g. double-click from Explorer/Finder),
        // paint Lightbox immediately in <10ms while scanning only its immediate sibling folder.
        let instantItem: ImageItem | null = null;
        if (options?.isDirectFileOpen) {
          instantItem = await api.getSingleImageItem(targetPath).catch(() => null);
          if (activeScanIdRef.current !== nextScanId) return;
          if (instantItem) {
            setActivePath(instantItem.path);
            setLightboxState({ items: [instantItem], index: 0 });
          }
        }

        const useRecursive = instantItem ? false : settings.recursiveScan;
        const started = await api.startScan(targetPath, useRecursive, nextScanId);
        if (activeScanIdRef.current !== nextScanId) return;
        pendingOpenImageRef.current = started.targetImagePath;
        setRootPath(started.rootPath);

        setRecentFolders((prev) => [
          started.rootPath,
          ...prev.filter((p) => p.toLowerCase() !== started.rootPath.toLowerCase()),
        ].slice(0, 12));
      } catch (e) {
        if (activeScanIdRef.current === nextScanId) {
          setScanning(false);
        }
        notify(`打开路径失败: ${String(e)}`);
      }
    },
    [settings.recursiveScan, notify]
  );

  const openPathRef = useRef(openPath);
  openPathRef.current = openPath;
  const initialCheckedRef = useRef(false);

  // Listen to streaming Rust scan batches (StrictMode-safe cleanup + ready gate + path deduplication)
  useEffect(() => {
    let disposed = false;
    let unBatch: (() => void) | null = null;
    let unDone: (() => void) | null = null;
    let unOpenFile: (() => void) | null = null;

    const pBatch = api
      .onScanBatch((ev) => {
        if (disposed || ev.scanId !== activeScanIdRef.current) return;
        setImages((prev) => {
          const seen = new Set(prev.map((item) => item.path));
          const uniqueIncoming = ev.images.filter((item) => {
            if (seen.has(item.path)) return false;
            seen.add(item.path);
            return true;
          });
          if (uniqueIncoming.length === 0) return prev;
          const next = prev.length === 0 ? uniqueIncoming : [...prev, ...uniqueIncoming];
          if (pendingOpenImageRef.current) {
            const targetLower = pendingOpenImageRef.current.toLowerCase();
            const idx = next.findIndex((i) => i.path.toLowerCase() === targetLower);
            if (idx >= 0) {
              setActivePath(next[idx].path);
              setLightboxState((curr) => {
                // If user already closed the instant lightbox, don't force it back open
                if (curr === null && prev.length > 0) return null;
                const currentPath = curr?.items[curr.index]?.path?.toLowerCase();
                const keepIdx = currentPath
                  ? next.findIndex((i) => i.path.toLowerCase() === currentPath)
                  : idx;
                return { items: next, index: keepIdx >= 0 ? keepIdx : idx };
              });
            }
          }
          return next;
        });
      })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unBatch = fn;
        }
      });

    const pDone = api
      .onScanDone((ev) => {
        if (disposed || ev.scanId !== activeScanIdRef.current) return;
        setScanning(false);
        setScanElapsedMs(ev.elapsedMs);
        pendingOpenImageRef.current = null;
      })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unDone = fn;
        }
      });

    const pOpenFile = api
      .onOpenFile((filePath) => {
        if (!disposed && filePath) {
          openPathRef.current(filePath, { isDirectFileOpen: true });
        }
      })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unOpenFile = fn;
        }
      });

    const ready = Promise.all([pBatch, pDone, pOpenFile]).then(() => undefined);
    listenersReadyRef.current = ready;

    // Check CLI / file-association launch argument once (wait until listeners are ready!)
    if (!initialCheckedRef.current) {
      ready.then(() => {
        if (disposed || initialCheckedRef.current) return;
        api.getInitialOpenPath().then((p) => {
          if (!disposed && p && !initialCheckedRef.current) {
            initialCheckedRef.current = true;
            openPathRef.current(p, { isDirectFileOpen: true });
          }
        });
      });
    }

    return () => {
      disposed = true;
      unBatch?.();
      unDone?.();
      unOpenFile?.();
    };
  }, []);

  const filteredImages = useMemo(
    () => filterAndSortImages(images, filter, favoritesSet),
    [images, filter, favoritesSet]
  );

  const activeItem = useMemo(
    () => images.find((i) => i.path === activePath) ?? null,
    [images, activePath]
  );

  const handleRequestMetadata = useCallback((paths: string[]) => {
    const fresh = paths.filter((p) => !requestedMetaRef.current.has(p));
    if (fresh.length === 0) return;
    fresh.forEach((p) => requestedMetaRef.current.add(p));
    api.readMetadataBatch(fresh).then((metas) => {
      const map = new Map(metas.map((m) => [m.path, m]));
      setImages((prev) =>
        prev.map((item) => {
          const m = map.get(item.path);
          if (!m || (m.width === item.width && m.height === item.height)) return item;
          return { ...item, width: m.width, height: m.height };
        })
      );
    });
  }, []);

  const toggleFavorite = useCallback((path: string) => {
    setFavorites((prev) =>
      prev.includes(path) ? prev.filter((p) => p !== path) : [path, ...prev]
    );
  }, []);

  const handleSelect = useCallback(
    (item: ImageItem, e: React.MouseEvent) => {
      const idx = filteredImages.findIndex((i) => i.path === item.path);
      setActivePath(item.path);

      if (e.shiftKey && lastClickedIndexRef.current !== null && idx >= 0) {
        const start = Math.min(lastClickedIndexRef.current, idx);
        const end = Math.max(lastClickedIndexRef.current, idx);
        const next = new Set(selectedPaths);
        for (let i = start; i <= end; i++) {
          next.add(filteredImages[i].path);
        }
        setSelectedPaths(next);
      } else if (e.ctrlKey || e.metaKey) {
        const next = new Set(selectedPaths);
        if (next.has(item.path)) next.delete(item.path);
        else next.add(item.path);
        setSelectedPaths(next);
        lastClickedIndexRef.current = idx;
      } else {
        setSelectedPaths(new Set([item.path]));
        lastClickedIndexRef.current = idx;
      }
    },
    [filteredImages, selectedPaths]
  );

  const handleToggleCheck = useCallback((path: string, e: React.MouseEvent) => {
    e.stopPropagation();
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  }, []);

  const handleRenameSingle = useCallback(
    async (sourcePath: string, newName: string) => {
      try {
        const res = await api.renameImage(sourcePath, newName, rootPath);
        setImages((prev) => prev.map((it) => (it.path === res.oldPath ? res.item : it)));
        setFavorites((prev) => prev.map((p) => (p === res.oldPath ? res.item.path : p)));
        setSelectedPaths((prev) => {
          if (!prev.has(res.oldPath)) return prev;
          const next = new Set(prev);
          next.delete(res.oldPath);
          next.add(res.item.path);
          return next;
        });
        if (activePath === res.oldPath) setActivePath(res.item.path);
        notify(`已重命名为 ${res.item.name}`);
      } catch (e) {
        notify(`重命名失败: ${String(e)}`);
      }
    },
    [rootPath, activePath, notify]
  );

  const handleBatchRenameDone = useCallback(
    (res: FileOpResult) => {
      const replaced = new Map(
        res.succeeded
          .filter((s) => s.item !== null)
          .map((s) => [s.sourcePath, s.item as ImageItem])
      );
      setImages((prev) => prev.map((it) => replaced.get(it.path) ?? it));
      setFavorites((prev) => prev.map((p) => replaced.get(p)?.path ?? p));
      setSelectedPaths(new Set());
      notify(
        `批量重命名完成：成功 ${res.succeeded.length} 个${
          res.failed.length > 0 ? `，失败 ${res.failed.length} 个` : ""
        }`
      );
    },
    [notify]
  );

  const handleDeletedPaths = useCallback((removed: string[]) => {
    if (removed.length === 0) return;
    const remSet = new Set(removed);
    setImages((prev) => prev.filter((it) => !remSet.has(it.path)));
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      removed.forEach((p) => next.delete(p));
      return next;
    });
    setActivePath((prev) => (prev && remSet.has(prev) ? null : prev));
    setFocusedExternalItem((prev) => (prev && remSet.has(prev.path) ? null : prev));
    setLightboxState((prev) => {
      if (!prev) return null;
      const nextItems = prev.items.filter((i) => !remSet.has(i.path));
      if (nextItems.length === 0) return null;
      return { items: nextItems, index: Math.min(prev.index, nextItems.length - 1) };
    });
  }, []);

  const handleDelete = useCallback(
    async (paths: string[], permanent = false) => {
      if (paths.length === 0) return;
      if (permanent && !window.confirm(`确定要永久删除这 ${paths.length} 个文件吗？此操作无法撤销！`)) {
        return;
      }
      const res = await api.deleteFiles(paths, permanent);
      const removed = res.succeeded.map((s) => s.sourcePath);
      handleDeletedPaths(removed);
      notify(
        `${permanent ? "已永久删除" : "已移入回收站"} ${removed.length} 个文件${
          res.failed.length > 0 ? `，失败 ${res.failed.length} 个` : ""
        }`
      );
    },
    [handleDeletedPaths, notify]
  );

  const handleCopyOrMove = useCallback(
    async (mode: "copy" | "move") => {
      const paths = Array.from(selectedPaths);
      if (paths.length === 0) return;
      const dest = await api.pickFolder();
      if (!dest) return;
      const res =
        mode === "copy"
          ? await api.copyFiles(paths, dest, rootPath)
          : await api.moveFiles(paths, dest, rootPath);
      if (mode === "move") {
        handleDeletedPaths(res.succeeded.map((s) => s.sourcePath));
      }
      notify(
        `${mode === "copy" ? "复制" : "移动"}完成：成功 ${res.succeeded.length} 个${
          res.failed.length > 0 ? `，失败 ${res.failed.length} 个` : ""
        }`
      );
    },
    [selectedPaths, rootPath, handleDeletedPaths, notify]
  );

  const handleCopyText = useCallback(
    (text: string, label: string) => {
      navigator.clipboard?.writeText(text).then(() => notify(`已复制${label}`));
    },
    [notify]
  );

  const jumpToVisualSearch = useCallback((path: string) => {
    setPendingVisualQuery(path);
    setActiveTab("visual");
  }, []);

  const selectedList = useMemo(() => Array.from(selectedPaths), [selectedPaths]);

  return (
    <div className="app-shell">
      {settings.bgImagePath && (
        <div
          className="app-bg-layer"
          style={{
            backgroundImage: `url("${rawImageUrl(settings.bgImagePath)}")`,
            opacity: settings.bgOpacity,
            filter: `blur(${settings.bgBlur}px)`,
          }}
        />
      )}

      <Sidebar
        activeTab={activeTab}
        onTabChange={setActiveTab}
        totalCount={images.length}
        favoriteCount={favorites.length}
        recentFolders={recentFolders}
        onPickFolder={async () => {
          const dir = await api.pickFolder();
          if (dir) openPath(dir);
        }}
        onPickImage={async () => {
          const file = await api.pickImageFile();
          if (file) openPath(file, { isDirectFileOpen: true });
        }}
        onOpenRecent={openPath}
        onOpenSettings={() => setShowSettings(true)}
      />

      <main className="main-area">
        <header className="topbar">
          <div className="topbar-left">
            <div className="path-pill" title={rootPath ?? "未选择目录"}>
              <FolderOpen size={14} />
              <span>{rootPath ?? "请选择包含图片或 PSD 的目录"}</span>
            </div>
            {scanning ? (
              <span className="badge" style={{ color: "var(--accent-hover)" }}>
                流式扫描中 · 已发现 {images.length} 张...
              </span>
            ) : (
              scanElapsedMs !== null && (
                <span className="badge">扫描完成 · {scanElapsedMs}ms</span>
              )
            )}
          </div>

          <div className="topbar-right">
            {scanning ? (
              <button
                className="btn btn-danger"
                onClick={() => {
                  activeScanIdRef.current += 1;
                  api.cancelScan();
                  setScanning(false);
                }}
              >
                <Square size={13} />
                停止扫描
              </button>
            ) : (
              rootPath && (
                <button className="btn" onClick={() => openPath(rootPath)}>
                  <RefreshCw size={14} />
                  重新扫描
                </button>
              )
            )}
          </div>
        </header>

        {activeTab === "library" && (
          <>
            <FilterBar
              filter={filter}
              onChange={setFilter}
              viewMode={viewMode}
              onViewModeChange={setViewMode}
              filteredCount={filteredImages.length}
              totalCount={images.length}
            />

            {selectedList.length > 1 && (
              <div className="selection-bar">
                <span>
                  已选中 <b>{selectedList.length}</b> 张图片
                </span>
                <div className="selection-actions">
                  <button
                    className="btn"
                    onClick={() =>
                      setSelectedPaths(new Set(filteredImages.map((i) => i.path)))
                    }
                  >
                    <CheckSquare size={14} />
                    全选当前结果
                  </button>
                  <button className="btn" onClick={() => setShowBatchRename(true)}>
                    <Edit3 size={14} />
                    批量重命名
                  </button>
                  <button className="btn" onClick={() => handleCopyOrMove("copy")}>
                    <Copy size={14} />
                    复制到...
                  </button>
                  <button className="btn" onClick={() => handleCopyOrMove("move")}>
                    <FolderInput size={14} />
                    移动到...
                  </button>
                  <button
                    className="btn btn-danger"
                    onClick={() => handleDelete(selectedList, false)}
                  >
                    <Trash2 size={14} />
                    移入回收站
                  </button>
                  <button
                    className="btn btn-danger"
                    onClick={() => handleDelete(selectedList, true)}
                  >
                    永久删除
                  </button>
                  <button
                    className="btn btn-ghost btn-icon"
                    title="取消多选"
                    onClick={() => setSelectedPaths(new Set())}
                  >
                    <X size={14} />
                  </button>
                </div>
              </div>
            )}

            <div className="workspace-body">
              <div className="gallery-pane">
                {filteredImages.length === 0 ? (
                  <div className="empty-state">
                    <Layers size={44} color="var(--text-muted)" />
                    <div style={{ fontSize: 16, fontWeight: 600 }}>
                      {rootPath ? "当前筛选条件下没有匹配图片" : "欢迎使用 PrismView"}
                    </div>
                    <div style={{ fontSize: 13, color: "var(--text-muted)", maxWidth: 420 }}>
                      {rootPath
                        ? "尝试清空搜索关键字或重置高级筛选条件。"
                        : "基于 Rust + Tauri 2 构建，专为数万张大图与超大 PSD 文件打造：零子进程流式 PSD 解码、多线程磁盘缩略图缓存、丝滑虚拟滚动。"}
                    </div>
                    {!rootPath && (
                      <button
                        className="btn btn-primary"
                        onClick={async () => {
                          const dir = await api.pickFolder();
                          if (dir) openPath(dir);
                        }}
                      >
                        <FolderOpen size={15} />
                        立即打开图片目录
                      </button>
                    )}
                  </div>
                ) : (
                  <VirtualGallery
                    items={filteredImages}
                    viewMode={viewMode}
                    density={settings.density}
                    selectedPaths={selectedPaths}
                    activePath={activePath}
                    favoritesSet={favoritesSet}
                    cacheVersion={cacheVersion}
                    onSelect={handleSelect}
                    onToggleCheck={handleToggleCheck}
                    onOpenLightbox={(idx) =>
                      setLightboxState({ items: filteredImages, index: idx })
                    }
                    onToggleFavorite={toggleFavorite}
                    onRequestMetadata={handleRequestMetadata}
                  />
                )}
              </div>

              <InspectorPanel
                item={activeItem}
                isFavorite={activeItem ? favoritesSet.has(activeItem.path) : false}
                cacheVersion={cacheVersion}
                onOpenLightbox={() => {
                  if (!activeItem) return;
                  const idx = filteredImages.findIndex((i) => i.path === activeItem.path);
                  setLightboxState({
                    items: idx >= 0 ? filteredImages : [activeItem],
                    index: Math.max(0, idx),
                  });
                }}
                onToggleFavorite={toggleFavorite}
                onRename={handleRenameSingle}
                onDelete={(p) => handleDelete([p], false)}
                onVisualSearchByImage={jumpToVisualSearch}
                onCopyText={handleCopyText}
              />
            </div>
          </>
        )}

        {activeTab === "favorites" && (
          <FavoritesView
            favoritePaths={favorites}
            cacheVersion={cacheVersion}
            onToggleFavorite={toggleFavorite}
            onRemoveInvalid={(paths) => {
              const bad = new Set(paths);
              setFavorites((prev) => prev.filter((p) => !bad.has(p)));
              notify(`已清理 ${paths.length} 条失效收藏`);
            }}
            onFocusItem={setFocusedExternalItem}
            onOpenLightbox={(list, idx) => setLightboxState({ items: list, index: idx })}
          />
        )}

        {activeTab === "duplicates" && (
          <DuplicatesView
            currentRoot={rootPath}
            cacheVersion={cacheVersion}
            onFocusItem={setFocusedExternalItem}
            onOpenLightbox={(list, idx) => setLightboxState({ items: list, index: idx })}
            onDeleted={handleDeletedPaths}
            onNotify={notify}
          />
        )}

        {activeTab === "visual" && (
          <VisualSearchView
            currentRoot={rootPath}
            pendingImageQuery={pendingVisualQuery}
            onConsumePendingImageQuery={() => setPendingVisualQuery(null)}
            cacheVersion={cacheVersion}
            onFocusItem={setFocusedExternalItem}
            onOpenLightbox={(list, idx) => setLightboxState({ items: list, index: idx })}
            onNotify={notify}
          />
        )}

        <StatusBar
          rootPath={rootPath}
          activeItem={activeTab === "library" ? activeItem : (focusedExternalItem ?? activeItem)}
          selectedPaths={activeTab === "library" ? selectedPaths : new Set()}
          filteredImages={filteredImages}
          totalImages={images}
          scanning={scanning}
          scanElapsedMs={scanElapsedMs}
          onCopyPath={(p) => handleCopyText(p, "文件路径")}
          onRevealInExplorer={(p) => api.revealInExplorer(p)}
        />
      </main>

      {lightboxState && (
        <LightboxViewer
          items={lightboxState.items}
          index={lightboxState.index}
          favoritesSet={favoritesSet}
          wheelMode={settings.wheelMode}
          cacheVersion={cacheVersion}
          onIndexChange={(idx) =>
            setLightboxState((prev) => (prev ? { ...prev, index: idx } : null))
          }
          onClose={() => setLightboxState(null)}
          onToggleFavorite={toggleFavorite}
          onDelete={(p) => handleDelete([p], false)}
          onVisualSearch={jumpToVisualSearch}
        />
      )}

      {showBatchRename && selectedList.length > 0 && (
        <BatchRenameModal
          sourcePaths={selectedList}
          rootPath={rootPath}
          onClose={() => setShowBatchRename(false)}
          onCompleted={handleBatchRenameDone}
        />
      )}

      {showSettings && (
        <SettingsModal
          settings={settings}
          onChange={setSettings}
          onCacheCleared={() => {
            setCacheVersion((v) => v + 1);
            notify("磁盘缓存已清空");
          }}
          onNotify={notify}
          onUpdateFound={(info) => {
            setShowSettings(false);
            setPendingUpdate(info);
          }}
          onClose={() => setShowSettings(false)}
        />
      )}

      {pendingUpdate && (
        <UpdateModal
          info={pendingUpdate}
          onSkipVersion={(ver) => {
            localStorage.setItem("imagetools_skipped_update_v1", ver);
            notify(`已跳过版本 v${ver}`);
          }}
          onClose={() => setPendingUpdate(null)}
        />
      )}

      {toast && <div className="toast">{toast}</div>}
    </div>
  );
}

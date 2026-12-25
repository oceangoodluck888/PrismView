import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import {
  ApplyAssociationResult,
  BatchRenameOptions,
  BatchRenamePreviewItem,
  BatchRenamePreviewResult,
  CacheStats,
  DuplicateScanResult,
  FavoritesResolveResult,
  FileAssociationState,
  FileOpResult,
  ImageItem,
  ImageMetadata,
  PsdInfo,
  RenameResult,
  ScanBatchEvent,
  ScanDoneEvent,
  ScanStarted,
  UpdateInfo,
  UpdateProgressEvent,
  VisualIndexProgress,
  VisualIndexState,
  VisualSearchResult,
} from "./types";

const isWindows =
  typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

function getProtocolOrigin(): string {
  if (isWindows) {
    const proto = typeof window !== "undefined" ? window.location.protocol : "http:";
    return `${proto}//imgtool.localhost`;
  }
  return "imgtool://localhost";
}

export function thumbUrl(path: string, maxDim = 360, version?: number): string {
  const origin = getProtocolOrigin();
  const v = version ? `&v=${version}` : "";
  return `${origin}/thumb?path=${encodeURIComponent(path)}&max=${maxDim}${v}`;
}

export function rawImageUrl(path: string, version?: number): string {
  const origin = getProtocolOrigin();
  const v = version ? `&v=${version}` : "";
  return `${origin}/raw?path=${encodeURIComponent(path)}${v}`;
}

export function psdPreviewUrl(path: string, w = 2560, h = 2560, version?: number): string {
  const origin = getProtocolOrigin();
  const v = version ? `&v=${version}` : "";
  return `${origin}/psd-preview?path=${encodeURIComponent(path)}&w=${w}&h=${h}${v}`;
}

export function psdTileUrl(
  path: string,
  x: number,
  y: number,
  w = 512,
  h = 512,
  dw?: number,
  dh?: number,
  version?: number
): string {
  const origin = getProtocolOrigin();
  const d = dw && dh ? `&dw=${dw}&dh=${dh}` : "";
  const v = version ? `&v=${version}` : "";
  return `${origin}/psd-tile?path=${encodeURIComponent(path)}&x=${x}&y=${y}&w=${w}&h=${h}${d}${v}`;
}

export const api = {
  getInitialOpenPath: () => invoke<string | null>("get_initial_open_path"),
  pickFolder: () => invoke<string | null>("pick_folder"),
  pickFolders: () => invoke<string[]>("pick_folders"),
  pickImageFile: () => invoke<string | null>("pick_image_file"),

  startScan: (targetPath: string, recursive = true, scanId?: number) =>
    invoke<ScanStarted>("start_scan", { targetPath, recursive, scanId }),
  cancelScan: () => invoke<void>("cancel_scan"),
  readMetadataBatch: (paths: string[]) =>
    invoke<ImageMetadata[]>("read_metadata_batch", { paths }),
  getSingleImageItem: (path: string) =>
    invoke<ImageItem>("get_single_image_item", { path }),

  getPsdInfo: (path: string) => invoke<PsdInfo>("get_psd_info", { path }),
  getCacheStats: () => invoke<CacheStats>("get_cache_stats"),
  clearCache: () => invoke<CacheStats>("clear_cache"),
  getFileAssociations: () => invoke<FileAssociationState>("get_file_associations"),
  applyFileAssociations: (extensions: string[]) =>
    invoke<ApplyAssociationResult>("apply_file_associations", { extensions }),
  openSystemDefaultApps: () => invoke<void>("open_system_default_apps"),
  getAppVersion: () => invoke<string>("get_app_version"),
  checkForUpdates: () => invoke<UpdateInfo>("check_for_updates"),
  downloadAndInstallUpdate: (
    assetUrl: string,
    assetName: string,
    expectedSize: number | null
  ) =>
    invoke<string>("download_and_install_update", {
      assetUrl,
      assetName,
      expectedSize,
    }),
  cancelUpdateDownload: () => invoke<void>("cancel_update_download"),
  openReleaseUrl: (url: string) => invoke<void>("open_release_url", { url }),

  resolveFavorites: (paths: string[]) =>
    invoke<FavoritesResolveResult>("resolve_favorites", { paths }),

  renameImage: (sourcePath: string, newName: string, rootPath?: string | null) =>
    invoke<RenameResult>("rename_image", { sourcePath, newName, rootPath: rootPath ?? null }),
  previewBatchRename: (sourcePaths: string[], options: BatchRenameOptions) =>
    invoke<BatchRenamePreviewResult>("preview_batch_rename", { sourcePaths, options }),
  executeBatchRename: (items: BatchRenamePreviewItem[], rootPath?: string | null) =>
    invoke<FileOpResult>("execute_batch_rename", { items, rootPath: rootPath ?? null }),

  copyFiles: (sourcePaths: string[], targetDir: string, rootPath?: string | null) =>
    invoke<FileOpResult>("copy_files", { sourcePaths, targetDir, rootPath: rootPath ?? null }),
  moveFiles: (sourcePaths: string[], targetDir: string, rootPath?: string | null) =>
    invoke<FileOpResult>("move_files", { sourcePaths, targetDir, rootPath: rootPath ?? null }),
  deleteFiles: (sourcePaths: string[], permanent: boolean) =>
    invoke<FileOpResult>("delete_files", { sourcePaths, permanent }),
  revealInExplorer: (path: string) => invoke<void>("reveal_in_explorer", { path }),

  scanDuplicates: (rootPaths: string[], includeSimilar: boolean, maxHamming = 6) =>
    invoke<DuplicateScanResult>("scan_duplicates", {
      rootPaths,
      includeSimilar,
      maxHamming,
    }),

  visualGetState: () => invoke<VisualIndexState>("visual_get_state"),
  visualAddScopes: (paths: string[]) => invoke<VisualIndexState>("visual_add_scopes", { paths }),
  visualToggleScope: (scopeId: string, enabled: boolean) =>
    invoke<VisualIndexState>("visual_toggle_scope", { scopeId, enabled }),
  visualRemoveScope: (scopeId: string) =>
    invoke<VisualIndexState>("visual_remove_scope", { scopeId }),
  visualClearIndex: () => invoke<VisualIndexState>("visual_clear_index"),
  visualCancelIndex: () => invoke<void>("visual_cancel_index"),
  visualRefreshIndex: () => invoke<VisualIndexState>("visual_refresh_index"),
  visualSearchByImage: (queryPath: string, limit = 60) =>
    invoke<VisualSearchResult>("visual_search_by_image", { queryPath, limit }),
  visualSearchByText: (query: string, limit = 60) =>
    invoke<VisualSearchResult>("visual_search_by_text", { query, limit }),

  onScanBatch: (cb: (payload: ScanBatchEvent) => void): Promise<UnlistenFn> =>
    listen<ScanBatchEvent>("scan:batch", (e) => cb(e.payload)),
  onScanDone: (cb: (payload: ScanDoneEvent) => void): Promise<UnlistenFn> =>
    listen<ScanDoneEvent>("scan:done", (e) => cb(e.payload)),
  onVisualProgress: (cb: (payload: VisualIndexProgress) => void): Promise<UnlistenFn> =>
    listen<VisualIndexProgress>("visual:progress", (e) => cb(e.payload)),
  onOpenFile: (cb: (path: string) => void): Promise<UnlistenFn> =>
    listen<string>("app:open-file", (e) => cb(e.payload)),
  onUpdateProgress: (cb: (payload: UpdateProgressEvent) => void): Promise<UnlistenFn> =>
    listen<UpdateProgressEvent>("update:progress", (e) => cb(e.payload)),
};

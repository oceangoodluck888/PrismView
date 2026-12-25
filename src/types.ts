export interface ImageItem {
  id: string;
  name: string;
  path: string;
  relativePath: string;
  directory: string;
  extension: string;
  sizeBytes: number;
  modifiedAt: string;
  modifiedMs: number;
  width: number | null;
  height: number | null;
  isPsd: boolean;
}

export interface ImageMetadata {
  path: string;
  width: number | null;
  height: number | null;
  canPreview: boolean;
}

export interface ScanIssue {
  path: string;
  reason: string;
}

export interface ScanStarted {
  scanId: number;
  rootPath: string;
  targetImagePath: string | null;
}

export interface ScanBatchEvent {
  scanId: number;
  rootPath: string;
  images: ImageItem[];
}

export interface ScanDoneEvent {
  scanId: number;
  rootPath: string;
  totalCount: number;
  elapsedMs: number;
  issues: ScanIssue[];
}

export interface PsdInfo {
  path: string;
  width: number;
  height: number;
  channels: number;
  depth: number;
  colorMode: number;
  compression: string;
  fastPath: boolean;
  hasThumbnail: boolean;
}

export interface CacheStats {
  cacheDir: string;
  fileCount: number;
  sizeBytes: number;
  maxSizeBytes: number;
}

export interface FavoriteInvalidItem {
  path: string;
  reason: string;
}

export interface FavoritesResolveResult {
  items: ImageItem[];
  invalid: FavoriteInvalidItem[];
}

export interface RenameResult {
  oldPath: string;
  item: ImageItem;
}

export interface BatchRenameOptions {
  pattern: string;
  replacement: string;
  prefix: string;
  suffix: string;
  startIndex: number;
  padding: number;
  caseSensitive: boolean;
}

export interface BatchRenamePreviewItem {
  sourcePath: string;
  originalName: string;
  targetName: string;
  targetPath: string;
  status: "ready" | "unchanged" | "exists" | "duplicate" | "invalid";
  reason: string | null;
}

export interface BatchRenamePreviewResult {
  items: BatchRenamePreviewItem[];
  hasBlockingErrors: boolean;
}

export interface FileOpSuccess {
  sourcePath: string;
  targetPath: string;
  item: ImageItem | null;
}

export interface FileOpFailure {
  sourcePath: string;
  reason: string;
}

export interface FileOpResult {
  kind: string;
  targetDirectory: string | null;
  succeeded: FileOpSuccess[];
  failed: FileOpFailure[];
}

export interface DuplicateGroup {
  id: string;
  kind: "exact" | "similar";
  distance: number;
  items: ImageItem[];
}

export interface DuplicateScanResult {
  rootPaths: string[];
  scannedCount: number;
  exactGroupCount: number;
  similarGroupCount: number;
  elapsedMs: number;
  groups: DuplicateGroup[];
  issues: ScanIssue[];
}

export interface VisualScope {
  id: string;
  path: string;
  enabled: boolean;
  indexedCount: number;
}

export interface VisualIndexProgress {
  state: "idle" | "indexing" | "ready" | "error";
  processed: number;
  total: number;
  message: string;
}

export interface VisualIndexState {
  scopes: VisualScope[];
  totalIndexed: number;
  progress: VisualIndexProgress;
}

export interface VisualSearchMatch {
  item: ImageItem;
  score: number;
}

export interface VisualSearchResult {
  mode: "image" | "text";
  query: string;
  elapsedMs: number;
  matches: VisualSearchMatch[];
}

export type ActiveTab = "library" | "favorites" | "duplicates" | "visual";
export type ViewMode = "grid" | "list";
export type Density = "compact" | "comfortable" | "spacious";
export type SortField =
  | "name"
  | "relativePath"
  | "modifiedAt"
  | "sizeBytes"
  | "dimensions"
  | "extension";
export type SortOrder = "asc" | "desc";
export type OrientationFilter = "all" | "landscape" | "portrait" | "square";

export interface FilterState {
  query: string;
  extensions: string[];
  minSizeKb: string;
  maxSizeKb: string;
  minWidth: string;
  maxWidth: string;
  minHeight: string;
  maxHeight: string;
  dateFrom: string;
  dateTo: string;
  orientation: OrientationFilter;
  favoritesOnly: boolean;
  sortBy: SortField;
  sortOrder: SortOrder;
}

export interface AppSettings {
  theme: "dark" | "light";
  density: Density;
  wheelMode: "zoom" | "navigate";
  bgImagePath: string;
  bgOpacity: number;
  bgBlur: number;
  recursiveScan: boolean;
  autoCheckUpdates: boolean;
}

export interface UpdateInfo {
  hasUpdate: boolean;
  currentVersion: string;
  latestVersion: string;
  releaseName: string;
  releaseNotes: string;
  releaseUrl: string;
  publishedAt: string | null;
  assetName: string | null;
  assetUrl: string | null;
  assetSize: number | null;
  canAutoInstall: boolean;
}

export interface UpdateProgressEvent {
  stage: "downloading" | "verifying" | "installing" | "done" | "cancelled" | "error";
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  speedBps: number;
  message: string;
}

export interface ExtensionAssociation {
  extension: string;
  label: string;
  isDefault: boolean;
  isRegistered: boolean;
  currentHandler: string | null;
  needsSystemConfirm: boolean;
}

export interface FileAssociationState {
  platform: "windows" | "macos" | "linux" | string;
  supported: boolean;
  canOpenSystemSettings: boolean;
  executablePath: string;
  items: ExtensionAssociation[];
  message: string | null;
}

export interface ApplyAssociationResult {
  state: FileAssociationState;
  appliedExtensions: string[];
  removedExtensions: string[];
  needsSystemConfirmExtensions: string[];
  message: string;
}

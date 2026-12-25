use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageItem {
    pub id: String,
    pub name: String,
    pub path: String,
    pub relative_path: String,
    pub directory: String,
    pub extension: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub modified_ms: i64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub is_psd: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageMetadata {
    pub path: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub can_preview: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanIssue {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStarted {
    pub scan_id: u64,
    pub root_path: String,
    pub target_image_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanBatchEvent {
    pub scan_id: u64,
    pub root_path: String,
    pub images: Vec<ImageItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanDoneEvent {
    pub scan_id: u64,
    pub root_path: String,
    pub total_count: usize,
    pub elapsed_ms: u64,
    pub issues: Vec<ScanIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PsdInfo {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub channels: u16,
    pub depth: u16,
    pub color_mode: u16,
    pub compression: String,
    pub fast_path: bool,
    pub has_thumbnail: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub cache_dir: String,
    pub file_count: usize,
    pub size_bytes: u64,
    pub max_size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteInvalidItem {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoritesResolveResult {
    pub items: Vec<ImageItem>,
    pub invalid: Vec<FavoriteInvalidItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameResult {
    pub old_path: String,
    pub item: ImageItem,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRenameOptions {
    pub pattern: String,
    pub replacement: String,
    pub prefix: String,
    pub suffix: String,
    pub start_index: i64,
    pub padding: usize,
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRenamePreviewItem {
    pub source_path: String,
    pub original_name: String,
    pub target_name: String,
    pub target_path: String,
    pub status: String, // "ready" | "unchanged" | "exists" | "duplicate" | "invalid"
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchRenamePreviewResult {
    pub items: Vec<BatchRenamePreviewItem>,
    pub has_blocking_errors: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileOpSuccess {
    pub source_path: String,
    pub target_path: String,
    pub item: Option<ImageItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileOpFailure {
    pub source_path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileOpResult {
    pub kind: String,
    pub target_directory: Option<String>,
    pub succeeded: Vec<FileOpSuccess>,
    pub failed: Vec<FileOpFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub id: String,
    pub kind: String, // "exact" | "similar"
    pub distance: u32,
    pub items: Vec<ImageItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanResult {
    pub root_paths: Vec<String>,
    pub scanned_count: usize,
    pub exact_group_count: usize,
    pub similar_group_count: usize,
    pub elapsed_ms: u64,
    pub groups: Vec<DuplicateGroup>,
    pub issues: Vec<ScanIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualScope {
    pub id: String,
    pub path: String,
    pub enabled: bool,
    pub indexed_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualIndexProgress {
    pub state: String, // "idle" | "indexing" | "ready" | "error"
    pub processed: usize,
    pub total: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualIndexState {
    pub scopes: Vec<VisualScope>,
    pub total_indexed: usize,
    pub progress: VisualIndexProgress,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualSearchMatch {
    pub item: ImageItem,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualSearchResult {
    pub mode: String, // "image" | "text"
    pub query: String,
    pub elapsed_ms: u64,
    pub matches: Vec<VisualSearchMatch>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionAssociation {
    pub extension: String,
    pub label: String,
    pub is_default: bool,
    pub is_registered: bool,
    pub current_handler: Option<String>,
    pub needs_system_confirm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAssociationState {
    pub platform: String,
    pub supported: bool,
    pub can_open_system_settings: bool,
    pub executable_path: String,
    pub items: Vec<ExtensionAssociation>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyAssociationResult {
    pub state: FileAssociationState,
    pub applied_extensions: Vec<String>,
    pub removed_extensions: Vec<String>,
    pub needs_system_confirm_extensions: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_name: String,
    pub release_notes: String,
    pub release_url: String,
    pub published_at: Option<String>,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: Option<u64>,
    pub can_auto_install: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub stage: String, // "downloading" | "verifying" | "installing" | "done" | "cancelled" | "error"
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f32,
    pub speed_bps: u64,
    pub message: String,
}

pub mod archive;
pub mod dir;
pub mod ops;
pub mod platform;
pub mod preview;
pub mod rename;
pub mod search;
pub mod updater;
pub mod watcher;
pub mod worker;

use crate::io::archive::{ArchiveFormat, CreateArchiveSummary, ExtractSummary};
use crate::io::ops::{EntryProperties, TransferSummary, TrashSummary};
use crate::io::preview::{PreviewContent, VideoFrameSlot, VideoPlaybackParams};
use crate::io::rename::{BatchRenameSummary, RenamePlan};
use crate::io::search::{SearchResultItem, SearchSummary};
use crate::io::updater::{PreparedUpdate, ReleaseInfo};
use crate::state::persist::{PersistedAppState, PreviewSettings};
use crate::state::PaneSide;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::SystemTime;

/// Metadata snapshot for a single directory entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntryInfo {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_hidden: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub metadata_error: Option<String>,
}

/// Mode of a dual-pane transfer task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferMode {
    Copy,
    Move,
}

/// Details of a destination name collision during copy/move.
#[derive(Debug, Clone)]
pub struct FileConflict {
    pub source_path: PathBuf,
    pub target_path: PathBuf,
    pub is_dir: bool,
    pub source_size: Option<u64>,
    pub source_modified: Option<SystemTime>,
    pub target_size: Option<u64>,
    pub target_modified: Option<SystemTime>,
    pub suggested_name: String,
}

/// User decision for a `FileConflict`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictResolution {
    Overwrite,
    OverwriteAll,
    Skip,
    SkipAll,
    Rename(String),
    CancelTask,
}

/// Commands sent from the UI thread to the background I/O worker.
#[derive(Debug, Clone)]
pub enum IoCommand {
    ReadDir {
        pane: PaneSide,
        tab_id: u64,
        path: PathBuf,
    },
    ResolveAndNavigate {
        pane: PaneSide,
        tab_id: u64,
        raw_input: String,
    },
    OpenFile {
        path: PathBuf,
    },
    OpenUrl {
        url: String,
    },
    CheckForUpdates {
        mirror_prefix: Option<String>,
    },
    DownloadUpdate {
        url: String,
        file_name: String,
        dest_dir: PathBuf,
        mirror_prefix: Option<String>,
        cancel_flag: Arc<AtomicBool>,
    },
    StageUpdate {
        version: String,
        url: String,
        file_name: String,
        mirror_prefix: Option<String>,
        cancel_flag: Arc<AtomicBool>,
    },
    CheckAndStageSilentUpdate {
        mirror_prefix: Option<String>,
        cancel_flag: Arc<AtomicBool>,
    },
    CreateDir {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        name: String,
    },
    CreateFile {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        name: String,
    },
    RenameEntry {
        pane: PaneSide,
        tab_id: u64,
        from: PathBuf,
        new_name: String,
    },
    TrashEntries {
        task_id: u64,
        pane: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        paths: Vec<PathBuf>,
        cancel_flag: Arc<AtomicBool>,
    },
    PermanentDeleteEntries {
        task_id: u64,
        pane: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        paths: Vec<PathBuf>,
        cancel_flag: Arc<AtomicBool>,
    },
    CopyEntries {
        task_id: u64,
        source_pane: PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        cancel_flag: Arc<AtomicBool>,
    },
    MoveEntries {
        task_id: u64,
        source_pane: PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        cancel_flag: Arc<AtomicBool>,
    },
    ResolveConflict {
        task_id: u64,
        resolution: ConflictResolution,
    },
    StartSearch {
        search_id: u64,
        root_dir: PathBuf,
        query: String,
        case_sensitive: bool,
        include_hidden: bool,
        max_results: usize,
        cancel_flag: Arc<AtomicBool>,
    },
    SyncWatchedDirs {
        dirs: HashSet<PathBuf>,
    },
    SaveAppState {
        config_dir: PathBuf,
        snapshot: PersistedAppState,
    },
    LoadPreview {
        request_id: u64,
        path: PathBuf,
        settings: PreviewSettings,
    },
    LoadPdfPage {
        request_id: u64,
        path: PathBuf,
        page: usize,
        max_dimension: u32,
    },
    LoadArchivePreviewDir {
        request_id: u64,
        archive_path: PathBuf,
        inner_dir: String,
    },
    LoadThumbnail {
        path: PathBuf,
        max_dimension: u32,
        custom_ffmpeg_dir: String,
    },
    BatchRename {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        plan: RenamePlan,
        cancel_flag: Arc<AtomicBool>,
    },
    ReadArchiveDir {
        pane: PaneSide,
        tab_id: u64,
        archive_path: PathBuf,
        inner_dir: String,
    },
    ExtractArchive {
        task_id: u64,
        archive_path: PathBuf,
        inner_dir: String,
        selected_inner_paths: Vec<String>,
        dest_dir: PathBuf,
        cancel_flag: Arc<AtomicBool>,
    },
    ReadNetworkInfo,
    StartVideoPlayback {
        params: VideoPlaybackParams,
        cancel_flag: Arc<AtomicBool>,
        frame_slot: VideoFrameSlot,
    },
    OpenTerminal {
        path: PathBuf,
    },
    LoadAppIcon {
        path: PathBuf,
    },
    InspectProperties {
        request_id: u64,
        path: PathBuf,
        cancel_flag: Arc<AtomicBool>,
    },
    CalculateDirSizes {
        pane: PaneSide,
        tab_id: u64,
        targets: Vec<PathBuf>,
        cancel_flag: Arc<AtomicBool>,
    },
    CreateArchive {
        task_id: u64,
        sources: Vec<PathBuf>,
        output_path: PathBuf,
        format: ArchiveFormat,
        cancel_flag: Arc<AtomicBool>,
    },
}

/// Events emitted by the background I/O worker back to the UI thread.
#[derive(Debug, Clone)]
pub enum IoEvent {
    DirLoaded {
        pane: PaneSide,
        tab_id: u64,
        path: PathBuf,
        result: Result<Vec<DirEntryInfo>, String>,
        disk_space: Option<platform::DiskSpaceInfo>,
    },
    PathResolved {
        pane: PaneSide,
        tab_id: u64,
        result: Result<(PathBuf, Option<PathBuf>), String>,
    },
    CreateDirFinished {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        result: Result<PathBuf, String>,
    },
    RenameFinished {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        result: Result<PathBuf, String>,
    },
    TaskProgress {
        task_id: u64,
        completed: usize,
        total: usize,
        bytes_done: u64,
        bytes_total: u64,
        current_item: Option<String>,
    },
    TaskConflict {
        task_id: u64,
        conflict: FileConflict,
    },
    TrashFinished {
        task_id: u64,
        pane: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        summary: TrashSummary,
    },
    TransferFinished {
        task_id: u64,
        source_pane: PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
        target_dir: PathBuf,
        summary: TransferSummary,
    },
    SearchBatch {
        search_id: u64,
        items: Vec<SearchResultItem>,
        scanned_count: usize,
    },
    SearchFinished {
        search_id: u64,
        summary: SearchSummary,
    },
    WatchedDirsChanged {
        dirs: Vec<PathBuf>,
    },
    PreviewLoaded {
        request_id: u64,
        path: PathBuf,
        content: PreviewContent,
    },
    ThumbnailLoaded {
        path: PathBuf,
        image: Option<(u32, u32, Vec<u8>)>,
    },
    VideoPlaybackFinished {
        session_id: u64,
        error: Option<String>,
    },
    BatchRenameFinished {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        summary: BatchRenameSummary,
    },
    ArchiveDirLoaded {
        pane: PaneSide,
        tab_id: u64,
        archive_path: PathBuf,
        inner_dir: String,
        result: Result<Vec<DirEntryInfo>, String>,
        disk_space: Option<platform::DiskSpaceInfo>,
    },
    ExtractFinished {
        task_id: u64,
        dest_dir: PathBuf,
        summary: ExtractSummary,
    },
    ActionError {
        message: String,
    },
    UpdateCheckFinished {
        result: Result<Option<ReleaseInfo>, String>,
    },
    UpdateDownloadProgress {
        downloaded: u64,
        total: Option<u64>,
    },
    UpdateExtracting {
        version: String,
    },
    UpdateDownloadFinished {
        result: Result<PathBuf, String>,
    },
    UpdateStageFinished {
        result: Result<PreparedUpdate, String>,
    },
    SilentUpdateStaged {
        result: Result<Option<PreparedUpdate>, String>,
    },
    NetworkInfoLoaded(platform::NetworkInfo),
    AppIconLoaded {
        path: PathBuf,
        icon: Option<platform::AppIconRgba>,
    },
    PropertiesLoaded {
        request_id: u64,
        result: Result<EntryProperties, String>,
    },
    DirSizesCalculated {
        pane: PaneSide,
        tab_id: u64,
        sizes: Vec<(PathBuf, u64)>,
    },
    CreateArchiveFinished {
        task_id: u64,
        output_dir: PathBuf,
        result: Result<CreateArchiveSummary, String>,
    },
}

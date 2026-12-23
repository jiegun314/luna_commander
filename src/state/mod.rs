pub mod actions;
pub mod pane;
pub mod persist;
pub mod preview;
pub mod search;
pub mod tasks;

use crate::io::platform::{build_sidebar_sections, NetworkInfo, SidebarEntry, SidebarSections};
use crate::io::rename::{RenameOptions, RenamePlan, RenameTarget};
use crate::io::updater::{
    detect_install_target_status, InstallTarget, PreparedUpdate, ReleaseInfo,
};
use crate::io::archive::ArchiveFormat;
use crate::io::ops::EntryProperties;
use crate::io::FileConflict;
use pane::PaneState;
use persist::{
    build_pane_from_persisted, ColumnWidths, PersistedAppState, Preferences, PreviewSettings,
};
use preview::PreviewState;
use search::SearchState;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use tasks::TaskRegistry;

/// One dragged file or directory entry with its screen-space origin for gathering animation.
#[derive(Debug, Clone)]
pub struct DragItemPreview {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub origin_pos: [f32; 2],
}

/// Valid drop destination currently hovered during a drag operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropTarget {
    pub pane: PaneSide,
    pub dir: PathBuf,
    pub folder_name: Option<String>,
}

/// Active inline rename editor state inside a file table Name cell.
#[derive(Debug, Clone)]
pub struct InlineRenameState {
    pub pane: PaneSide,
    pub tab_id: u64,
    pub from: PathBuf,
    pub is_dir: bool,
    pub input: String,
    pub just_opened: bool,
}

/// Pending slow-click inline rename waiting to ensure the click is not a double-click.
#[derive(Debug, Clone)]
pub struct PendingInlineRename {
    pub pane: PaneSide,
    pub tab_id: u64,
    pub from: PathBuf,
    pub is_dir: bool,
    pub name: String,
    pub trigger_at: Instant,
}

/// Active mouse drag-and-drop state across dual panes.
#[derive(Debug, Clone)]
pub struct DragDropState {
    pub source_pane: PaneSide,
    pub source_tab_id: u64,
    pub source_dir: PathBuf,
    pub items: Vec<DragItemPreview>,
    pub press_pos: [f32; 2],
    pub active: bool,
    pub started_at: Option<Instant>,
    pub hovered_target: Option<DropTarget>,
    pub hovered_favorites: bool,
    pub hovered_quick_apps: bool,
}

/// Returns `true` if `item` can be pinned to the "应用直达" launcher
/// (any file such as `.exe`/`.lnk`/binary, or a macOS `.app` bundle directory).
pub fn is_app_launch_candidate(item: &DragItemPreview) -> bool {
    !item.is_dir
        || item
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
}

/// Pure path-level check whether `target_dir` is a valid drop destination for `items`
/// (rejects empty sources, dropping into the same parent directory, or dropping a folder into itself/descendant).
pub fn is_valid_drop_target(items: &[DragItemPreview], target_dir: &Path) -> bool {
    if items.is_empty() {
        return false;
    }
    for item in items {
        if item.path.parent() == Some(target_dir) {
            return false;
        }
        if target_dir == item.path || target_dir.starts_with(&item.path) {
            return false;
        }
    }
    true
}

/// Pure helper returning `true` when an active drag pointer has moved onto or past the
/// window viewport edge, indicating the user is dragging files out of the application window.
pub fn is_pointer_leaving_window(
    viewport_rect: [f32; 4],
    hover_pos: Option<[f32; 2]>,
    latest_pos: Option<[f32; 2]>,
) -> bool {
    const EDGE_MARGIN: f32 = 3.0;
    let Some([x, y]) = hover_pos else {
        return true;
    };
    let [min_x, min_y, max_x, max_y] = viewport_rect;
    let _ = latest_pos;
    x <= min_x + EDGE_MARGIN
        || x >= max_x - EDGE_MARGIN
        || y <= min_y + EDGE_MARGIN
        || y >= max_y - EDGE_MARGIN
}

/// Extracts unique filesystem paths from external OS `DroppedFileHandle` events.
pub fn collect_dropped_paths(dropped: &[egui::DroppedFileHandle]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for file in dropped {
        let p = file.path();
        if !p.as_os_str().is_empty() && !paths.iter().any(|existing: &PathBuf| existing == p) {
            paths.push(p.to_path_buf());
        }
    }
    paths
}

/// Which pane currently holds keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaneSide {
    Left,
    Right,
}

impl PaneSide {
    /// Returns the opposite pane side (destination for dual-pane operations).
    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Modal dialog currently blocking underlying pane shortcuts.
#[derive(Debug, Clone)]
pub enum ActiveModal {
    Mkdir {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        input: String,
        error: Option<String>,
        just_opened: bool,
    },
    NewFile {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        input: String,
        error: Option<String>,
        just_opened: bool,
    },
    ConfirmPermanentDelete {
        pane: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        paths: Vec<PathBuf>,
    },
    Rename {
        pane: PaneSide,
        tab_id: u64,
        from: PathBuf,
        is_dir: bool,
        input: String,
        error: Option<String>,
        just_opened: bool,
    },
    ConfirmTrash {
        pane: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        paths: Vec<PathBuf>,
    },
    ConfirmTransfer {
        is_move: bool,
        source_pane: PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
        target_dir: PathBuf,
        sources: Vec<PathBuf>,
    },
    ConfirmDropTransfer {
        source_pane: PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
        target_dir: PathBuf,
        sources: Vec<PathBuf>,
    },
    Conflict {
        task_id: u64,
        conflict: FileConflict,
        rename_input: String,
        rename_mode: bool,
        error: Option<String>,
        just_opened: bool,
    },
    MultiRename {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        targets: Vec<RenameTarget>,
        existing_siblings: HashSet<String>,
        options: RenameOptions,
        plan: RenamePlan,
        just_opened: bool,
    },
    ShortcutsHelp,
    About,
    PreviewSettings {
        draft: PreviewSettings,
        ffmpeg_status: String,
    },
    Hotlist {
        current_dir: PathBuf,
        entries: Vec<(String, PathBuf)>,
        favorites: Vec<(String, PathBuf)>,
        recent: Vec<PathBuf>,
    },
    Properties {
        request_id: u64,
        path: PathBuf,
        properties: Option<Result<EntryProperties, String>>,
        cancel_flag: Arc<AtomicBool>,
    },
    CreateArchive {
        source_pane: PaneSide,
        source_tab_id: u64,
        target_dir: PathBuf,
        sources: Vec<PathBuf>,
        archive_name: String,
        format: ArchiveFormat,
        error: Option<String>,
        just_opened: bool,
    },
}

/// UI state for the collapsible left navigation sidebar.
pub struct SidebarState {
    pub sections: SidebarSections,
    pub quick_apps: Vec<SidebarEntry>,
    pub quick_app_icons: HashMap<PathBuf, Option<egui::TextureHandle>>,
    pub quick_app_icons_requested: HashSet<PathBuf>,
    pub quick_expanded: bool,
    pub favorites_expanded: bool,
    pub quick_apps_expanded: bool,
    pub locations_expanded: bool,
    pub favorites_customized: bool,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            sections: build_sidebar_sections(),
            quick_apps: Vec::new(),
            quick_app_icons: HashMap::new(),
            quick_app_icons_requested: HashSet::new(),
            quick_expanded: true,
            favorites_expanded: true,
            quick_apps_expanded: true,
            locations_expanded: true,
            favorites_customized: false,
        }
    }
}

impl SidebarState {
    /// Adds an app/executable to `quick_apps` if not already present. Returns `true` if inserted.
    pub fn add_quick_app(&mut self, label: String, path: PathBuf) -> bool {
        if self.quick_apps.iter().any(|e| e.path == path) {
            return false;
        }
        let clean_label = label.strip_suffix(".app").unwrap_or(&label).to_string();
        self.quick_apps.push(SidebarEntry {
            label: clean_label,
            badge: "APP".to_string(),
            path,
        });
        true
    }

    /// Removes the app matching `path` from `quick_apps`. Returns `true` if removed.
    pub fn remove_quick_app(&mut self, path: &Path) -> bool {
        let before = self.quick_apps.len();
        self.quick_apps.retain(|e| e.path != path);
        if self.quick_apps.len() != before {
            self.quick_app_icons.remove(path);
            self.quick_app_icons_requested.remove(path);
            true
        } else {
            false
        }
    }
    /// Adds a folder to `favorites` if not already present. Returns `true` if inserted.
    pub fn add_favorite(&mut self, label: String, path: PathBuf) -> bool {
        if self.sections.favorites.iter().any(|e| e.path == path) {
            return false;
        }
        self.sections.favorites.push(SidebarEntry {
            label,
            badge: String::new(),
            path,
        });
        self.favorites_customized = true;
        true
    }

    /// Removes the favorite matching `path`. Returns `true` if removed.
    pub fn remove_favorite(&mut self, path: &Path) -> bool {
        let before = self.sections.favorites.len();
        self.sections.favorites.retain(|e| e.path != path);
        let removed = self.sections.favorites.len() != before;
        if removed {
            self.favorites_customized = true;
        }
        removed
    }
}

/// Current state of the GitHub Releases online updater.
#[derive(Debug, Clone, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_version: String,
    },
    Available(ReleaseInfo),
    Downloading {
        downloaded: u64,
        total: Option<u64>,
    },
    Extracting {
        version: String,
    },
    Downloaded(PathBuf),
    ReadyToInstall(PreparedUpdate),
    Error(String),
}

/// Root application state shared across UI rendering and event handling.
pub struct AppState {
    pub left_pane: PaneState,
    pub right_pane: PaneState,
    pub active_side: PaneSide,
    pub modal: Option<ActiveModal>,
    pub conflict_queue: VecDeque<(u64, FileConflict)>,
    pub tasks: TaskRegistry,
    pub search: SearchState,
    pub preview: PreviewState,
    pub sidebar: SidebarState,
    pub column_widths: ColumnWidths,
    pub column_reset_epoch: u64,
    pub last_window_size: Option<(i32, i32)>,
    pub preferences: Preferences,
    pub preview_settings: PreviewSettings,
    pub status_message: Option<String>,
    pub update_status: UpdateStatus,
    pub install_target: InstallTarget,
    pub update_mirror_input: String,
    pub update_cancel: Option<Arc<AtomicBool>>,
    pub pending_silent_install: Option<PreparedUpdate>,
    pub pending_immediate_restart: Option<PreparedUpdate>,
    pub silent_update_started: bool,
    pub auto_restart_on_stage: bool,
    pub drag_drop: Option<DragDropState>,
    pub inline_rename: Option<InlineRenameState>,
    pub pending_inline_rename: Option<PendingInlineRename>,
    pub network_info: Option<NetworkInfo>,
    pub file_clipboard: Option<FileClipboardState>,
    next_tab_id: u64,
    next_properties_request_id: u64,
}

/// Internal clipboard tracking Copy/Cut state for file operations (`Cmd/Ctrl+C/X/V`).
#[derive(Debug, Clone)]
pub struct FileClipboardState {
    pub paths: Vec<PathBuf>,
    pub is_cut: bool,
    pub os_change_count: Option<isize>,
}

/// Pure resolver choosing what to paste given the internal clipboard state and live OS clipboard.
/// Prevents stale internal Cut/Copy entries from firing after the user copied unrelated text externally.
pub fn resolve_clipboard_paste(
    internal: Option<&FileClipboardState>,
    os_paths: Vec<PathBuf>,
    current_change_count: Option<isize>,
) -> (Vec<PathBuf>, bool) {
    if let Some(clip) = internal {
        let same_os_generation = match (clip.os_change_count, current_change_count) {
            (Some(saved), Some(now)) => saved == now,
            (None, None) => true,
            _ => false,
        };
        if same_os_generation {
            return (clip.paths.clone(), clip.is_cut);
        }
    }
    if !os_paths.is_empty() {
        (os_paths, false)
    } else {
        (Vec::new(), false)
    }
}

impl AppState {
    /// Creates initial dual-pane state starting at `left_dir` and `right_dir`.
    pub fn new(left_dir: PathBuf, right_dir: PathBuf) -> Self {
        Self {
            left_pane: PaneState::new(1, left_dir),
            right_pane: PaneState::new(2, right_dir),
            active_side: PaneSide::Left,
            modal: None,
            conflict_queue: VecDeque::new(),
            tasks: TaskRegistry::new(),
            search: SearchState::new(),
            preview: PreviewState::new(),
            sidebar: SidebarState::default(),
            column_widths: ColumnWidths::default(),
            column_reset_epoch: 0,
            last_window_size: None,
            preferences: Preferences::default(),
            preview_settings: PreviewSettings::default(),
            status_message: None,
            update_status: UpdateStatus::Idle,
            install_target: detect_install_target_status(),
            update_mirror_input: String::new(),
            update_cancel: None,
            pending_silent_install: None,
            pending_immediate_restart: None,
            silent_update_started: false,
            auto_restart_on_stage: false,
            drag_drop: None,
            inline_rename: None,
            pending_inline_rename: None,
            network_info: None,
            file_clipboard: None,
            next_tab_id: 3,
            next_properties_request_id: 1,
        }
    }

    /// Restores `AppState` from a sanitized `PersistedAppState` snapshot.
    pub fn from_persisted(persisted: &PersistedAppState, warning: Option<String>) -> Self {
        let mut next_tab_id = 1u64;
        let left_pane = build_pane_from_persisted(&persisted.left_pane, &mut next_tab_id);
        let right_pane = build_pane_from_persisted(&persisted.right_pane, &mut next_tab_id);
        let mut sidebar = SidebarState::default();
        if let Some(favs) = &persisted.favorites {
            sidebar.sections.favorites = favs
                .iter()
                .map(|f| SidebarEntry {
                    label: f.label.clone(),
                    badge: f.badge.clone(),
                    path: f.path.clone(),
                })
                .collect();
            sidebar.favorites_customized = true;
        }
        sidebar.quick_apps = persisted
            .quick_apps
            .iter()
            .map(|a| SidebarEntry {
                label: a.label.clone(),
                badge: if a.badge.is_empty() {
                    "APP".to_string()
                } else {
                    a.badge.clone()
                },
                path: a.path.clone(),
            })
            .collect();
        let preview_settings = persisted.preview_settings.clone().clamped();
        let mut preview = PreviewState::new();
        preview.markdown_raw_mode = !preview_settings.markdown_default_rendered;
        Self {
            left_pane,
            right_pane,
            active_side: persisted.active_side.into(),
            modal: None,
            conflict_queue: VecDeque::new(),
            tasks: TaskRegistry::new(),
            search: SearchState::new(),
            preview,
            sidebar,
            column_widths: persisted.column_widths.clamped(),
            column_reset_epoch: 0,
            last_window_size: None,
            preferences: persisted.preferences.clamped(),
            preview_settings,
            status_message: warning,
            update_status: UpdateStatus::Idle,
            install_target: detect_install_target_status(),
            update_mirror_input: persisted.update_mirror.clone(),
            update_cancel: None,
            pending_silent_install: None,
            pending_immediate_restart: None,
            silent_update_started: false,
            auto_restart_on_stage: false,
            drag_drop: None,
            inline_rename: None,
            pending_inline_rename: None,
            network_info: None,
            file_clipboard: None,
            next_tab_id,
            next_properties_request_id: 1,
        }
    }

    /// Allocates a unique tab identifier for future tabs.
    pub fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    /// Resets column widths to defaults whenever the application window size changes.
    pub fn sync_window_size(&mut self, width: f32, height: f32) {
        let dims = (width.round() as i32, height.round() as i32);
        if self.last_window_size != Some(dims) {
            self.last_window_size = Some(dims);
            self.column_widths = ColumnWidths::default();
            self.column_reset_epoch = self.column_reset_epoch.wrapping_add(1);
        }
    }

    /// Allocates a monotonically increasing request id for async Properties queries.
    pub fn alloc_properties_request_id(&mut self) -> u64 {
        let id = self.next_properties_request_id;
        self.next_properties_request_id = self.next_properties_request_id.wrapping_add(1).max(1);
        id
    }

    /// Returns a reference to the currently active pane.
    pub fn active_pane(&self) -> &PaneState {
        self.pane(self.active_side)
    }

    /// Returns a mutable reference to the currently active pane.
    pub fn active_pane_mut(&mut self) -> &mut PaneState {
        self.pane_mut(self.active_side)
    }

    /// Returns a reference to the specified pane.
    pub fn pane(&self, side: PaneSide) -> &PaneState {
        match side {
            PaneSide::Left => &self.left_pane,
            PaneSide::Right => &self.right_pane,
        }
    }

    /// Returns a mutable reference to the specified pane.
    pub fn pane_mut(&mut self, side: PaneSide) -> &mut PaneState {
        match side {
            PaneSide::Left => &mut self.left_pane,
            PaneSide::Right => &mut self.right_pane,
        }
    }

    /// Switches keyboard focus between the Left and Right panes.
    pub fn toggle_active_side(&mut self) {
        self.active_side = self.active_side.opposite();
    }

    /// Returns `(left_tab_id, new_left_path), (right_tab_id, new_right_path)` for swapping
    /// active pane directories, or `None` if either active tab is inside an archive.
    pub fn swap_pane_paths(&self) -> Option<((u64, PathBuf), (u64, PathBuf))> {
        let left_tab = self.left_pane.active_tab();
        let right_tab = self.right_pane.active_tab();
        if left_tab.archive_location.is_some() || right_tab.archive_location.is_some() {
            return None;
        }
        Some((
            (left_tab.id, right_tab.current_path.clone()),
            (right_tab.id, left_tab.current_path.clone()),
        ))
    }

    /// Collects the deduplicated set of host directories currently open across all tabs.
    pub fn collect_watched_dirs(&self) -> HashSet<PathBuf> {
        let mut dirs = HashSet::new();
        for tab in &self.left_pane.tabs {
            if tab.archive_location.is_none() {
                dirs.insert(tab.current_path.clone());
            }
        }
        for tab in &self.right_pane.tabs {
            if tab.archive_location.is_none() {
                dirs.insert(tab.current_path.clone());
            }
        }
        dirs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn collect_watched_dirs_deduplicates_across_tabs_and_updates_on_close() {
        let dir_a = TempDir::new().expect("tempdir a");
        let dir_b = TempDir::new().expect("tempdir b");
        let mut app = AppState::new(dir_a.path().to_path_buf(), dir_a.path().to_path_buf());

        // Left and Right both open dir_a -> deduplicated to 1 entry
        assert_eq!(app.collect_watched_dirs().len(), 1);

        // Open new tab on Right and navigate to dir_b -> 2 entries
        let id = app.alloc_tab_id();
        app.right_pane.open_new_tab(id);
        app.right_pane.active_tab_mut().current_path = dir_b.path().to_path_buf();
        assert_eq!(app.collect_watched_dirs().len(), 2);

        // Close that tab -> back to 1 entry
        app.right_pane.close_tab(1, dir_a.path().to_path_buf());
        assert_eq!(app.collect_watched_dirs().len(), 1);
    }

    #[test]
    fn sync_window_size_resets_column_widths_on_resize_only() {
        let dir = TempDir::new().expect("tempdir");
        let mut app = AppState::new(dir.path().to_path_buf(), dir.path().to_path_buf());
        app.column_widths = ColumnWidths {
            name: 350.0,
            size: 120.0,
            modified: 190.0,
        };

        // Startup sync resets to defaults and bumps epoch.
        app.sync_window_size(1200.0, 800.0);
        assert_eq!(app.column_widths, ColumnWidths::default());
        assert_eq!(app.column_reset_epoch, 1);

        // Simulate user adjustment while window size stays unchanged.
        app.column_widths.size = 110.0;
        app.sync_window_size(1200.2, 799.8);
        assert_eq!(app.column_widths.size, 110.0);
        assert_eq!(app.column_reset_epoch, 1);

        // Resizing the window resets back to defaults and bumps epoch.
        app.sync_window_size(1440.0, 900.0);
        assert_eq!(app.column_widths, ColumnWidths::default());
        assert_eq!(app.column_reset_epoch, 2);
    }

    #[test]
    fn is_valid_drop_target_blocks_same_dir_self_and_descendant() {
        let items = vec![
            DragItemPreview {
                path: PathBuf::from("/tmp/src/folder_a"),
                name: "folder_a".to_string(),
                is_dir: true,
                origin_pos: [10.0, 20.0],
            },
            DragItemPreview {
                path: PathBuf::from("/tmp/src/file.txt"),
                name: "file.txt".to_string(),
                is_dir: false,
                origin_pos: [10.0, 40.0],
            },
        ];

        assert!(!is_valid_drop_target(&[], Path::new("/tmp/dst")));
        assert!(!is_valid_drop_target(&items, Path::new("/tmp/src")));
        assert!(!is_valid_drop_target(
            &items,
            Path::new("/tmp/src/folder_a")
        ));
        assert!(!is_valid_drop_target(
            &items,
            Path::new("/tmp/src/folder_a/sub")
        ));
        assert!(is_valid_drop_target(&items, Path::new("/tmp/src/folder_b")));
        assert!(is_valid_drop_target(&items, Path::new("/tmp/dst")));
    }

    #[derive(Debug)]
    struct DummyDroppedFile(PathBuf);

    impl egui::DroppedFile for DummyDroppedFile {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("unused in test".to_string())
        }
    }

    #[test]
    fn collect_dropped_paths_deduplicates_and_skips_empty_paths() {
        let dropped: Vec<egui::DroppedFileHandle> = vec![
            std::sync::Arc::new(DummyDroppedFile(PathBuf::from("/tmp/a.txt"))),
            std::sync::Arc::new(DummyDroppedFile(PathBuf::new())),
            std::sync::Arc::new(DummyDroppedFile(PathBuf::from("/tmp/a.txt"))),
            std::sync::Arc::new(DummyDroppedFile(PathBuf::from("/tmp/b_dir"))),
        ];
        assert_eq!(
            collect_dropped_paths(&dropped),
            vec![PathBuf::from("/tmp/a.txt"), PathBuf::from("/tmp/b_dir")]
        );
    }

    #[test]
    fn is_pointer_leaving_window_detects_edges_and_outside_hover() {
        let vp = [0.0, 0.0, 1280.0, 800.0];
        assert!(!is_pointer_leaving_window(
            vp,
            Some([640.0, 400.0]),
            Some([640.0, 400.0])
        ));
        assert!(is_pointer_leaving_window(
            vp,
            Some([1.0, 400.0]),
            Some([1.0, 400.0])
        ));
        assert!(is_pointer_leaving_window(
            vp,
            Some([1279.0, 400.0]),
            Some([1279.0, 400.0])
        ));
        assert!(is_pointer_leaving_window(
            vp,
            Some([640.0, 2.0]),
            Some([640.0, 2.0])
        ));
        assert!(is_pointer_leaving_window(
            vp,
            Some([640.0, 799.0]),
            Some([640.0, 799.0])
        ));
        assert!(is_pointer_leaving_window(vp, None, Some([10.0, 400.0])));
    }

    #[test]
    fn resolve_clipboard_paste_ignores_stale_internal_cut_after_external_change() {
        let clip = FileClipboardState {
            paths: vec![PathBuf::from("/tmp/old.txt")],
            is_cut: true,
            os_change_count: Some(10),
        };
        // Same changeCount -> internal cut is preserved.
        assert_eq!(
            resolve_clipboard_paste(Some(&clip), vec![PathBuf::from("/tmp/old.txt")], Some(10)),
            (vec![PathBuf::from("/tmp/old.txt")], true)
        );
        // External text copy bumped changeCount (no file URLs) -> must NOT paste stale cut!
        assert_eq!(
            resolve_clipboard_paste(Some(&clip), vec![], Some(11)),
            (vec![], false)
        );
        // External Finder copy bumped changeCount (new file URLs) -> pastes new files as Copy.
        assert_eq!(
            resolve_clipboard_paste(Some(&clip), vec![PathBuf::from("/tmp/new.txt")], Some(11)),
            (vec![PathBuf::from("/tmp/new.txt")], false)
        );
    }
}

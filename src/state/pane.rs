use crate::io::archive::ArchiveLocation;
use crate::io::dir::sort_entries;
use crate::io::platform::DiskSpaceInfo;
use crate::io::DirEntryInfo;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Single clickable segment in the top breadcrumb bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreadcrumbSegment {
    pub label: String,
    pub full_path: PathBuf,
}

/// Splits `path` into clickable ancestor segments from root down to the current directory.
pub fn split_breadcrumb_segments(path: &Path) -> Vec<BreadcrumbSegment> {
    let mut segments = Vec::new();
    let mut acc = PathBuf::new();
    let mut root_label = String::new();

    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => {
                acc.push(prefix.as_os_str());
                root_label = prefix.as_os_str().to_string_lossy().into_owned();
            }
            Component::RootDir => {
                acc.push(comp.as_os_str());
                let label = if root_label.is_empty() {
                    comp.as_os_str().to_string_lossy().into_owned()
                } else {
                    format!("{root_label}{}", comp.as_os_str().to_string_lossy())
                };
                segments.push(BreadcrumbSegment {
                    label,
                    full_path: acc.clone(),
                });
            }
            Component::Normal(part) => {
                acc.push(part);
                segments.push(BreadcrumbSegment {
                    label: part.to_string_lossy().into_owned(),
                    full_path: acc.clone(),
                });
            }
            Component::CurDir | Component::ParentDir => {}
        }
    }

    if segments.is_empty() {
        segments.push(BreadcrumbSegment {
            label: path.to_string_lossy().into_owned(),
            full_path: path.to_path_buf(),
        });
    }
    segments
}

/// Visual layout mode for displaying directory entries in a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Details,
    List,
    LargeIcons,
    Cards,
}

impl ViewMode {
    pub const ALL: [ViewMode; 4] = [
        ViewMode::Details,
        ViewMode::List,
        ViewMode::LargeIcons,
        ViewMode::Cards,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Details => "详细信息",
            ViewMode::List => "列表",
            ViewMode::LargeIcons => "大图标",
            ViewMode::Cards => "卡片",
        }
    }
}

/// Column used to sort entries in a file table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Extension,
    Size,
    Modified,
}

/// Total Commander-style lock mode for a directory tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabLockMode {
    #[default]
    Unlocked,
    /// Locked to `locked_root`; cannot be closed, and directory navigation opens a new tab.
    Locked,
    /// Cannot be closed; directory changes are allowed while remembering `locked_root`.
    LockedAllowChange,
}

/// Active sort configuration for a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortOrder {
    pub column: SortColumn,
    pub ascending: bool,
}

impl Default for SortOrder {
    fn default() -> Self {
        Self {
            column: SortColumn::Name,
            ascending: true,
        }
    }
}

/// State of a single directory tab inside a pane.
pub struct TabState {
    pub id: u64,
    pub current_path: PathBuf,
    pub archive_location: Option<ArchiveLocation>,
    pub path_input: String,
    pub path_editing: bool,
    pub focus_path_requested: bool,
    pub history: Vec<PathBuf>,
    pub forward_history: Vec<PathBuf>,
    pub skip_history_push: bool,
    pub entries: Vec<DirEntryInfo>,
    pub visible_indices: Vec<usize>,
    pub sort_order: SortOrder,
    pub filter_text: String,
    pub filter_open: bool,
    pub focus_filter_requested: bool,
    pub cursor_index: usize,
    pub selected_paths: HashSet<PathBuf>,
    pub selection_anchor: Option<usize>,
    pub pending_focus_path: Option<PathBuf>,
    pub scroll_to_cursor: bool,
    pub is_loading: bool,
    pub error: Option<String>,
    pub show_hidden: bool,
    pub view_mode: ViewMode,
    pub lock_mode: TabLockMode,
    pub locked_root: Option<PathBuf>,
    pub disk_space: Option<DiskSpaceInfo>,
}

impl TabState {
    /// Creates a new tab initialized at `initial_path`.
    pub fn new(id: u64, initial_path: PathBuf) -> Self {
        let path_input = initial_path.to_string_lossy().into_owned();
        Self {
            id,
            current_path: initial_path,
            archive_location: None,
            path_input,
            path_editing: false,
            focus_path_requested: false,
            history: Vec::new(),
            forward_history: Vec::new(),
            skip_history_push: false,
            entries: Vec::new(),
            visible_indices: Vec::new(),
            sort_order: SortOrder::default(),
            filter_text: String::new(),
            filter_open: false,
            focus_filter_requested: false,
            cursor_index: 0,
            selected_paths: HashSet::new(),
            selection_anchor: None,
            pending_focus_path: None,
            scroll_to_cursor: false,
            is_loading: true,
            error: None,
            show_hidden: false,
            view_mode: ViewMode::Details,
            lock_mode: TabLockMode::Unlocked,
            locked_root: None,
            disk_space: None,
        }
    }

    /// Returns `true` if there is a previous directory in this tab's back history.
    pub fn can_go_back(&self) -> bool {
        !self.history.is_empty()
    }

    /// Returns `true` if there is a directory in this tab's forward history.
    pub fn can_go_forward(&self) -> bool {
        !self.forward_history.is_empty()
    }

    /// Pops the previous directory to navigate back to, saving `current_path` in `forward_history`.
    pub fn pop_history_back(&mut self) -> Option<PathBuf> {
        let target = self.history.pop()?;
        if self.forward_history.last() != Some(&self.current_path) {
            self.forward_history.push(self.current_path.clone());
        }
        self.skip_history_push = true;
        Some(target)
    }

    /// Pops the next directory to navigate forward to, saving `current_path` in `history`.
    pub fn pop_history_forward(&mut self) -> Option<PathBuf> {
        let target = self.forward_history.pop()?;
        if self.history.last() != Some(&self.current_path) {
            self.history.push(self.current_path.clone());
        }
        self.skip_history_push = true;
        Some(target)
    }

    /// Returns `true` if the tab is in any locked mode.
    pub fn is_locked(&self) -> bool {
        self.lock_mode != TabLockMode::Unlocked
    }

    /// Updates the lock mode for this tab, capturing `locked_root` as needed.
    pub fn set_lock_mode(&mut self, mode: TabLockMode) {
        self.lock_mode = mode;
        match mode {
            TabLockMode::Unlocked => {
                self.locked_root = None;
            }
            TabLockMode::Locked => {
                self.locked_root = Some(self.current_path.clone());
            }
            TabLockMode::LockedAllowChange => {
                if self.locked_root.is_none() {
                    self.locked_root = Some(self.current_path.clone());
                }
            }
        }
    }

    /// Returns the number of currently visible rows after filtering.
    pub fn visible_len(&self) -> usize {
        self.visible_indices.len()
    }

    /// Returns the entry at `visible_row`, if in bounds.
    pub fn visible_entry(&self, visible_row: usize) -> Option<&DirEntryInfo> {
        let idx = *self.visible_indices.get(visible_row)?;
        self.entries.get(idx)
    }

    /// Returns the entry currently under the cursor, if any.
    pub fn cursor_entry(&self) -> Option<&DirEntryInfo> {
        self.visible_entry(self.cursor_index)
    }

    /// Toggles selection of the cursor entry (excluding `..`) and advances cursor by 1.
    pub fn toggle_select_and_advance(&mut self) {
        if let Some(entry) = self.visible_entry(self.cursor_index)
            && entry.name != ".."
        {
            let path = entry.path.clone();
            if !self.selected_paths.remove(&path) {
                self.selected_paths.insert(path);
            }
        }
        self.move_cursor(1);
    }

    /// Selects all currently visible entries (excluding `..`).
    pub fn select_all_visible(&mut self) {
        for &idx in &self.visible_indices {
            if let Some(entry) = self.entries.get(idx)
                && entry.name != ".."
            {
                self.selected_paths.insert(entry.path.clone());
            }
        }
    }

    /// Clears all selections in this tab.
    pub fn deselect_all(&mut self) {
        self.selected_paths.clear();
        self.selection_anchor = None;
    }

    /// Inverts selection across currently visible entries (excluding `..`).
    pub fn invert_selection(&mut self) {
        for &idx in &self.visible_indices {
            if let Some(entry) = self.entries.get(idx)
                && entry.name != ".."
            {
                let path = &entry.path;
                if !self.selected_paths.remove(path) {
                    self.selected_paths.insert(path.clone());
                }
            }
        }
    }

    /// Returns `(visible_count, total_visible_bytes)` for entries in this tab (excluding `..`).
    pub fn visible_stats(&self) -> (usize, u64) {
        let mut count = 0usize;
        let mut bytes = 0u64;
        for &idx in &self.visible_indices {
            if let Some(entry) = self.entries.get(idx)
                && entry.name != ".."
            {
                count += 1;
                bytes = bytes.saturating_add(entry.size.unwrap_or(0));
            }
        }
        (count, bytes)
    }

    /// Returns `(selected_count, total_selected_bytes)` for entries in this tab.
    pub fn selection_stats(&self) -> (usize, u64) {
        if self.selected_paths.is_empty() {
            return (0, 0);
        }
        let mut count = 0usize;
        let mut bytes = 0u64;
        for entry in &self.entries {
            if self.selected_paths.contains(&entry.path) {
                count += 1;
                bytes = bytes.saturating_add(entry.size.unwrap_or(0));
            }
        }
        (count, bytes)
    }

    /// Collects target paths for file operations:
    /// uses `selected_paths` if non-empty, otherwise the entry under `cursor_index`.
    /// Always excludes `..` parent entries.
    pub fn collect_target_paths(&self) -> Vec<PathBuf> {
        if !self.selected_paths.is_empty() {
            return self
                .entries
                .iter()
                .filter(|e| e.name != ".." && self.selected_paths.contains(&e.path))
                .map(|e| e.path.clone())
                .collect();
        }

        if let Some(entry) = self.cursor_entry()
            && entry.name != ".."
        {
            return vec![entry.path.clone()];
        }

        Vec::new()
    }

    /// Removes successfully deleted/moved paths from `selected_paths`.
    pub fn remove_selected_paths(&mut self, removed: &[PathBuf]) {
        for path in removed {
            self.selected_paths.remove(path);
        }
    }

    /// Moves the cursor by `delta` rows, clamping to valid bounds and requesting scroll.
    pub fn move_cursor(&mut self, delta: isize) {
        let len = self.visible_len();
        if len == 0 {
            self.cursor_index = 0;
            return;
        }
        let max_idx = len - 1;
        let next = if delta < 0 {
            self.cursor_index.saturating_sub(delta.unsigned_abs())
        } else {
            self.cursor_index.saturating_add(delta as usize).min(max_idx)
        };
        if next != self.cursor_index {
            self.cursor_index = next;
        }
        self.scroll_to_cursor = true;
    }

    /// Sets the cursor to an explicit row index, clamping to valid bounds.
    pub fn set_cursor(&mut self, index: usize, scroll: bool) {
        let len = self.visible_len();
        if len == 0 {
            self.cursor_index = 0;
        } else {
            self.cursor_index = index.min(len - 1);
        }
        if scroll {
            self.scroll_to_cursor = true;
        }
    }

    /// Handles a mouse row click with optional Cmd/Ctrl (toggle) and Shift (range) modifiers.
    pub fn click_select_row(&mut self, row: usize, cmd_or_ctrl: bool, shift: bool) {
        let len = self.visible_len();
        if len == 0 {
            self.cursor_index = 0;
            self.selection_anchor = None;
            return;
        }
        let target = row.min(len - 1);

        if shift {
            let anchor = self.selection_anchor.unwrap_or(self.cursor_index).min(len - 1);
            if !cmd_or_ctrl {
                self.selected_paths.clear();
            }
            let (start, end) = if anchor <= target {
                (anchor, target)
            } else {
                (target, anchor)
            };
            for idx in start..=end {
                if let Some(entry) = self.visible_entry(idx)
                    && entry.name != ".."
                {
                    self.selected_paths.insert(entry.path.clone());
                }
            }
            self.selection_anchor = Some(anchor);
            self.cursor_index = target;
        } else if cmd_or_ctrl {
            if let Some(entry) = self.visible_entry(target)
                && entry.name != ".."
            {
                let path = entry.path.clone();
                if !self.selected_paths.remove(&path) {
                    self.selected_paths.insert(path);
                }
            }
            self.selection_anchor = Some(target);
            self.cursor_index = target;
        } else {
            self.selected_paths.clear();
            self.selection_anchor = Some(target);
            self.cursor_index = target;
        }
    }

    /// Prepares selection and cursor when right-clicking `row_idx` for a context menu.
    ///
    /// Preserves existing `selected_paths` if the clicked entry is already selected;
    /// otherwise clears stale selections and moves the cursor to `row_idx`.
    pub fn prepare_context_menu(&mut self, row_idx: usize) {
        let Some(entry_path) = self.visible_entry(row_idx).map(|e| e.path.clone()) else {
            return;
        };
        if !self.selected_paths.contains(&entry_path) {
            self.selected_paths.clear();
        }
        self.set_cursor(row_idx, false);
    }

    /// Updates sort column/direction and re-sorts entries in place.
    pub fn toggle_or_set_sort(&mut self, column: SortColumn) {
        if self.sort_order.column == column {
            self.sort_order.ascending = !self.sort_order.ascending;
        } else {
            self.sort_order.column = column;
            self.sort_order.ascending = true;
        }
        sort_entries(
            &mut self.entries,
            self.sort_order.column,
            self.sort_order.ascending,
        );
        self.rebuild_visible_indices();
        self.clamp_cursor();
    }

    /// Toggles whether dotfiles / hidden entries are shown.
    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.rebuild_visible_indices();
        let visible_set: HashSet<&PathBuf> = self
            .visible_indices
            .iter()
            .filter_map(|&idx| self.entries.get(idx).map(|e| &e.path))
            .collect();
        self.selected_paths.retain(|p| visible_set.contains(p));
        self.clamp_cursor();
    }

    /// Applies directory read results from the background worker.
    pub fn apply_loaded_entries(
        &mut self,
        path: PathBuf,
        result: Result<Vec<DirEntryInfo>, String>,
    ) {
        self.is_loading = false;
        let was_in_archive = self.archive_location.is_some();
        self.archive_location = None;
        let path_changed = was_in_archive || self.current_path != path;
        let prev_cursor_path = if !path_changed {
            self.cursor_entry().map(|e| e.path.clone())
        } else {
            None
        };
        if path_changed {
            if !self.skip_history_push {
                if self.history.last() != Some(&self.current_path) {
                    self.history.push(self.current_path.clone());
                    const MAX_HISTORY: usize = 64;
                    if self.history.len() > MAX_HISTORY {
                        let excess = self.history.len() - MAX_HISTORY;
                        self.history.drain(0..excess);
                    }
                }
                self.forward_history.clear();
            }
            self.skip_history_push = false;
            self.current_path = path.clone();
            self.selected_paths.clear();
        } else {
            self.skip_history_push = false;
        }
        self.path_input = path.to_string_lossy().into_owned();

        match result {
            Ok(mut entries) => {
                self.error = None;
                sort_entries(
                    &mut entries,
                    self.sort_order.column,
                    self.sort_order.ascending,
                );
                let existing_paths: HashSet<&PathBuf> = entries.iter().map(|e| &e.path).collect();
                self.selected_paths.retain(|p| existing_paths.contains(p));
                self.entries = entries;
                self.rebuild_visible_indices();

                if let Some(target_path) = self.pending_focus_path.take()
                    && let Some(row) = self
                        .visible_indices
                        .iter()
                        .position(|&idx| self.entries[idx].path == target_path)
                {
                    self.cursor_index = row;
                    self.scroll_to_cursor = true;
                } else if path_changed {
                    self.cursor_index = 0;
                    self.scroll_to_cursor = true;
                } else if let Some(prev_path) = prev_cursor_path
                    && let Some(row) = self
                        .visible_indices
                        .iter()
                        .position(|&idx| self.entries[idx].path == prev_path)
                {
                    self.cursor_index = row;
                } else {
                    self.clamp_cursor();
                }
            }
            Err(err) => {
                self.error = Some(err);
                self.entries.clear();
                self.visible_indices.clear();
                self.cursor_index = 0;
            }
        }
    }

    /// Applies virtual directory entries loaded from a `.zip` or `.tar.gz` archive.
    pub fn apply_archive_entries(
        &mut self,
        archive_path: PathBuf,
        inner_dir: String,
        result: Result<Vec<DirEntryInfo>, String>,
    ) {
        self.is_loading = false;
        let next_loc = ArchiveLocation {
            archive_path: archive_path.clone(),
            inner_dir: inner_dir.clone(),
        };
        let loc_changed = self.archive_location.as_ref() != Some(&next_loc);
        self.archive_location = Some(next_loc);
        self.path_input = if inner_dir.is_empty() {
            format!("{}::/", archive_path.display())
        } else {
            format!("{}::/{inner_dir}", archive_path.display())
        };
        if loc_changed {
            self.selected_paths.clear();
        }

        match result {
            Ok(mut entries) => {
                self.error = None;
                sort_entries(
                    &mut entries,
                    self.sort_order.column,
                    self.sort_order.ascending,
                );
                self.entries = entries;
                self.rebuild_visible_indices();
                self.cursor_index = 0;
                self.scroll_to_cursor = true;
            }
            Err(err) => {
                self.error = Some(err);
                self.entries.clear();
                self.visible_indices.clear();
                self.cursor_index = 0;
            }
        }
    }

    /// Updates `filter_text` in memory, rebuilds visible rows, and clamps cursor.
    #[allow(dead_code)]
    pub fn set_filter(&mut self, filter: String) {
        self.filter_text = filter;
        self.rebuild_visible_indices();
        self.clamp_cursor();
        self.scroll_to_cursor = true;
    }

    /// Clears `filter_text`, restores full visible list, and clamps cursor.
    pub fn clear_filter(&mut self) {
        self.filter_text.clear();
        self.rebuild_visible_indices();
        self.clamp_cursor();
        self.scroll_to_cursor = true;
    }

    /// Rebuilds `visible_indices` based on `show_hidden` and `filter_text`.
    /// Always preserves `..` at the top regardless of the active filter.
    pub fn rebuild_visible_indices(&mut self) {
        let needle = self.filter_text.trim().to_lowercase();
        self.visible_indices.clear();
        for (idx, entry) in self.entries.iter().enumerate() {
            if entry.name == ".." {
                self.visible_indices.push(idx);
                continue;
            }
            if !self.show_hidden && entry.is_hidden {
                continue;
            }
            if !needle.is_empty() && !entry.name.to_lowercase().contains(&needle) {
                continue;
            }
            self.visible_indices.push(idx);
        }
    }

    pub fn clamp_cursor(&mut self) {
        let len = self.visible_len();
        if len == 0 {
            self.cursor_index = 0;
        } else if self.cursor_index >= len {
            self.cursor_index = len - 1;
        }
    }
}

/// Container for one side's tabs.
pub struct PaneState {
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
}

impl PaneState {
    /// Creates a pane with a single initial tab at `initial_path`.
    pub fn new(initial_tab_id: u64, initial_path: PathBuf) -> Self {
        Self {
            tabs: vec![TabState::new(initial_tab_id, initial_path)],
            active_tab: 0,
        }
    }

    /// Returns a reference to the active tab.
    pub fn active_tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    /// Returns a mutable reference to the active tab.
    pub fn active_tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab]
    }

    /// Looks up a tab by its unique ID.
    pub fn tab_by_id_mut(&mut self, tab_id: u64) -> Option<&mut TabState> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    /// Opens a new tab inheriting the active tab's current directory and activates it.
    pub fn open_new_tab(&mut self, tab_id: u64) -> PathBuf {
        let path = self.active_tab().current_path.clone();
        self.tabs.push(TabState::new(tab_id, path.clone()));
        self.active_tab = self.tabs.len() - 1;
        path
    }

    /// Closes the tab at `index`. If it is the last remaining tab, resets it
    /// to `fallback_dir` so the pane never becomes empty, returning `Some((tab_id, path))`
    /// when a directory reload is needed.
    pub fn close_tab(&mut self, index: usize, fallback_dir: PathBuf) -> Option<(u64, PathBuf)> {
        if index >= self.tabs.len() {
            return None;
        }
        if self.tabs[index].is_locked() {
            return None;
        }
        if self.tabs.len() <= 1 {
            let tab = &mut self.tabs[0];
            tab.filter_text.clear();
            tab.filter_open = false;
            tab.selected_paths.clear();
            if tab.current_path != fallback_dir {
                tab.is_loading = true;
                return Some((tab.id, fallback_dir));
            }
            tab.rebuild_visible_indices();
            tab.clamp_cursor();
            return None;
        }

        self.tabs.remove(index);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if index < self.active_tab {
            self.active_tab -= 1;
        }
        None
    }

    /// Switches to the next tab (wrapping around).
    pub fn next_tab(&mut self) {
        if self.tabs.len() > 1 {
            self.active_tab = (self.active_tab + 1) % self.tabs.len();
        }
    }

    /// Switches to the previous tab (wrapping around).
    pub fn prev_tab(&mut self) {
        if self.tabs.len() > 1 {
            self.active_tab = (self.active_tab + self.tabs.len() - 1) % self.tabs.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(name: &str, is_dir: bool, is_hidden: bool, size: Option<u64>) -> DirEntryInfo {
        DirEntryInfo {
            name: name.to_string(),
            path: PathBuf::from(format!("/tmp/{name}")),
            is_dir,
            is_symlink: false,
            is_hidden,
            size,
            modified: None,
            metadata_error: None,
        }
    }

    #[test]
    fn cursor_movement_clamps_and_requests_scroll() {
        let mut tab = TabState::new(1, PathBuf::from("/tmp"));
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry("a.txt", false, false, Some(10)),
                make_entry("b.txt", false, false, Some(20)),
                make_entry("c.txt", false, false, Some(30)),
            ]),
        );
        tab.scroll_to_cursor = false;

        tab.move_cursor(10);
        assert_eq!(tab.cursor_index, 2);
        assert!(tab.scroll_to_cursor);

        tab.scroll_to_cursor = false;
        tab.move_cursor(-10);
        assert_eq!(tab.cursor_index, 0);
        assert!(tab.scroll_to_cursor);
    }

    #[test]
    fn hidden_entries_filtered_until_toggled() {
        let mut tab = TabState::new(1, PathBuf::from("/tmp"));
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry(".git", true, true, None),
                make_entry("src", true, false, None),
                make_entry("README.md", false, false, Some(128)),
            ]),
        );
        assert_eq!(tab.visible_len(), 2);

        tab.toggle_hidden();
        assert_eq!(tab.visible_len(), 3);
    }

    #[test]
    fn toggle_select_and_select_all_compute_stats_and_prune_on_refresh() {
        let mut tab = TabState::new(1, PathBuf::from("/tmp"));
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry("..", true, false, None),
                make_entry("docs", true, false, None),
                make_entry("a.txt", false, false, Some(100)),
                make_entry("b.txt", false, false, Some(250)),
            ]),
        );

        // Cursor at 0 ("..") -> Space should not select ".." and should advance to 1
        tab.toggle_select_and_advance();
        assert_eq!(tab.selection_stats(), (0, 0));
        assert_eq!(tab.cursor_index, 1);

        // Toggle "docs" (index 1) and "a.txt" (index 2)
        tab.toggle_select_and_advance();
        tab.toggle_select_and_advance();
        assert_eq!(tab.selection_stats(), (2, 100));
        assert_eq!(tab.cursor_index, 3);

        // Select all visible (excludes "..")
        tab.select_all_visible();
        assert_eq!(tab.selection_stats(), (3, 350));

        // Refresh without "a.txt" -> stale path is pruned, pending_focus_path focuses "b.txt"
        tab.pending_focus_path = Some(PathBuf::from("/tmp/b.txt"));
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry("docs", true, false, None),
                make_entry("b.txt", false, false, Some(250)),
            ]),
        );
        assert_eq!(tab.selection_stats(), (2, 250));
        assert_eq!(tab.cursor_index, 1);
    }

    #[test]
    fn collect_target_paths_excludes_parent_and_prefers_selection() {
        let mut tab = TabState::new(1, PathBuf::from("/tmp"));
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry("..", true, false, None),
                make_entry("one.txt", false, false, Some(10)),
                make_entry("two.txt", false, false, Some(20)),
            ]),
        );

        // Cursor on ".." -> empty target list
        tab.set_cursor(0, false);
        assert!(tab.collect_target_paths().is_empty());

        // Cursor on "one.txt" with no selection -> returns ["one.txt"]
        tab.set_cursor(1, false);
        assert_eq!(tab.collect_target_paths(), vec![PathBuf::from("/tmp/one.txt")]);

        // With selection -> returns selected paths only
        tab.selected_paths.insert(PathBuf::from("/tmp/two.txt"));
        assert_eq!(tab.collect_target_paths(), vec![PathBuf::from("/tmp/two.txt")]);

        // Removing selected path & reloading fewer entries clamps cursor_index
        tab.remove_selected_paths(&[PathBuf::from("/tmp/two.txt")]);
        assert!(tab.selected_paths.is_empty());
        tab.set_cursor(2, false);
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![make_entry("..", true, false, None)]),
        );
        assert_eq!(tab.cursor_index, 0);
    }

    #[test]
    fn multi_tab_independence_last_tab_reset_and_stale_dir_loaded_discard() {
        use crate::state::{AppState, PaneSide};
        use tempfile::TempDir;

        let dir_a = TempDir::new().expect("tempdir a");
        let dir_b = TempDir::new().expect("tempdir b");
        let mut app = AppState::new(dir_a.path().to_path_buf(), dir_b.path().to_path_buf());

        // Open 2 new tabs on Left pane; Right pane remains untouched (1 tab).
        let id3 = app.alloc_tab_id();
        let inherited = app.left_pane.open_new_tab(id3);
        assert_eq!(inherited, dir_a.path());
        assert_eq!(app.left_pane.tabs.len(), 2);
        assert_eq!(app.left_pane.active_tab, 1);
        assert_eq!(app.right_pane.tabs.len(), 1);

        // Close tab 1 (id3); stale DirLoaded for id3 must be safely discarded.
        app.left_pane.close_tab(1, dir_a.path().to_path_buf());
        assert_eq!(app.left_pane.tabs.len(), 1);
        assert!(app.pane_mut(PaneSide::Left).tab_by_id_mut(id3).is_none());

        // Closing the last remaining tab resets it to fallback_dir without becoming empty.
        let reload = app.left_pane.close_tab(0, dir_b.path().to_path_buf());
        assert_eq!(app.left_pane.tabs.len(), 1);
        assert_eq!(reload, Some((1, dir_b.path().to_path_buf())));
    }

    #[test]
    fn quick_filter_preserves_parent_clamps_cursor_and_restores_all() {
        use tempfile::TempDir;

        let dir = TempDir::new().expect("tempdir");
        let mut tab = TabState::new(1, dir.path().to_path_buf());
        tab.apply_loaded_entries(
            dir.path().to_path_buf(),
            Ok(vec![
                make_entry("..", true, false, None),
                make_entry("alpha.rs", false, false, Some(10)),
                make_entry("beta.txt", false, false, Some(20)),
                make_entry("gamma.rs", false, false, Some(30)),
            ]),
        );

        tab.set_cursor(3, false);
        tab.set_filter(".rs".to_string());

        // ".." is preserved at index 0, plus alpha.rs and gamma.rs -> 3 visible rows
        assert_eq!(tab.visible_len(), 3);
        assert_eq!(tab.visible_entry(0).unwrap().name, "..");
        assert_eq!(tab.cursor_index, 2); // clamped from 3 to 2
        assert!(tab.scroll_to_cursor);

        // Select all visible excludes ".."
        tab.select_all_visible();
        assert_eq!(tab.selected_paths.len(), 2);

        // Clear filter restores all 4 entries
        tab.clear_filter();
        assert_eq!(tab.visible_len(), 4);
    }

    #[test]
    fn external_refresh_preserves_existing_selection_and_cursor_item() {
        use tempfile::TempDir;

        let dir = TempDir::new().expect("tempdir");
        let p = dir.path();
        let mut tab = TabState::new(1, p.to_path_buf());
        let entry = |name: &str| DirEntryInfo {
            name: name.to_string(),
            path: p.join(name),
            is_dir: false,
            is_symlink: false,
            is_hidden: false,
            size: Some(10),
            modified: None,
            metadata_error: None,
        };

        tab.apply_loaded_entries(
            p.to_path_buf(),
            Ok(vec![entry("b.txt"), entry("c.txt"), entry("d.txt")]),
        );
        // Select b.txt and d.txt; place cursor on c.txt (index 1)
        tab.selected_paths.insert(p.join("b.txt"));
        tab.selected_paths.insert(p.join("d.txt"));
        tab.set_cursor(1, false);

        // External change: a.txt added before c.txt, d.txt deleted
        tab.apply_loaded_entries(
            p.to_path_buf(),
            Ok(vec![entry("a.txt"), entry("b.txt"), entry("c.txt")]),
        );

        // b.txt remains selected, d.txt pruned, cursor follows c.txt to index 2
        assert!(tab.selected_paths.contains(&p.join("b.txt")));
        assert!(!tab.selected_paths.contains(&p.join("d.txt")));
        assert_eq!(tab.cursor_entry().unwrap().name, "c.txt");
        assert_eq!(tab.cursor_index, 2);

        // External change: c.txt deleted -> cursor clamps safely to last valid index
        tab.apply_loaded_entries(p.to_path_buf(), Ok(vec![entry("a.txt")]));
        assert_eq!(tab.cursor_index, 0);
    }

    #[test]
    fn atomic_save_temp_file_and_rename_preserves_selection_and_clamps_cursor() {
        use tempfile::TempDir;

        let dir = TempDir::new().expect("tempdir");
        let p = dir.path();
        let mut tab = TabState::new(1, p.to_path_buf());
        let entry = |name: &str| DirEntryInfo {
            name: name.to_string(),
            path: p.join(name),
            is_dir: false,
            is_symlink: false,
            is_hidden: false,
            size: Some(64),
            modified: None,
            metadata_error: None,
        };

        // Initial state: doc.txt selected, cursor on notes.txt
        tab.apply_loaded_entries(
            p.to_path_buf(),
            Ok(vec![entry("doc.txt"), entry("notes.txt")]),
        );
        tab.selected_paths.insert(p.join("doc.txt"));
        tab.set_cursor(1, false);

        // Step 1: macOS app creates transient ".doc.txt.sb-123.tmp" during atomic save
        tab.apply_loaded_entries(
            p.to_path_buf(),
            Ok(vec![
                entry(".doc.txt.sb-123.tmp"),
                entry("doc.txt"),
                entry("notes.txt"),
            ]),
        );
        assert!(tab.selected_paths.contains(&p.join("doc.txt")));
        assert_eq!(tab.cursor_entry().unwrap().name, "notes.txt");

        // Step 2: temp file renamed over doc.txt and removed
        tab.apply_loaded_entries(
            p.to_path_buf(),
            Ok(vec![entry("doc.txt"), entry("notes.txt")]),
        );
        assert!(tab.selected_paths.contains(&p.join("doc.txt")));
        assert_eq!(tab.cursor_entry().unwrap().name, "notes.txt");
        assert!(tab.cursor_index < tab.visible_len());
    }

    #[test]
    fn breadcrumb_segments_split_nested_path_and_allow_ancestor_navigation() {
        use tempfile::TempDir;

        let root = TempDir::new().expect("tempdir");
        let nested = root.path().join("alpha/beta/gamma");
        std::fs::create_dir_all(&nested).unwrap();

        let segments = split_breadcrumb_segments(&nested);
        let labels: Vec<&str> = segments.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.ends_with(&["alpha", "beta", "gamma"]));

        let beta_seg = segments.iter().find(|s| s.label == "beta").unwrap();
        assert_eq!(beta_seg.full_path, root.path().join("alpha/beta"));
    }

    #[test]
    fn show_hidden_toggle_filters_dotfiles_and_clamps_cursor() {
        let mut tab = TabState::new(1, PathBuf::from("/tmp"));
        tab.show_hidden = true;
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry("a.txt", false, false, Some(10)),
                make_entry(".DS_Store", false, true, Some(20)),
                make_entry(".gitkeep", false, true, Some(0)),
            ]),
        );
        assert_eq!(tab.visible_len(), 3);
        tab.set_cursor(2, false);

        tab.toggle_hidden();
        assert!(!tab.show_hidden);
        assert_eq!(tab.visible_len(), 1);
        assert_eq!(tab.cursor_index, 0);
    }

    #[test]
    fn prepare_context_menu_preserves_multi_select_or_switches_to_unselected() {
        let mut tab = TabState::new(1, PathBuf::from("/tmp"));
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry("a.txt", false, false, Some(10)),
                make_entry("b.txt", false, false, Some(20)),
                make_entry("c.txt", false, false, Some(30)),
            ]),
        );

        tab.selected_paths.insert(PathBuf::from("/tmp/a.txt"));
        tab.selected_paths.insert(PathBuf::from("/tmp/b.txt"));

        // Right-clicking an already-selected item preserves the multi-selection
        tab.prepare_context_menu(1);
        assert_eq!(tab.selected_paths.len(), 2);
        assert_eq!(tab.cursor_index, 1);

        // Right-clicking an unselected item clears old selection and targets that item
        tab.prepare_context_menu(2);
        assert!(tab.selected_paths.is_empty());
        assert_eq!(tab.cursor_index, 2);
        assert_eq!(
            tab.collect_target_paths(),
            vec![PathBuf::from("/tmp/c.txt")]
        );
    }

    #[test]
    fn click_select_row_supports_cmd_toggle_and_shift_range() {
        let mut tab = TabState::new(1, PathBuf::from("/tmp"));
        tab.apply_loaded_entries(
            PathBuf::from("/tmp"),
            Ok(vec![
                make_entry("..", true, false, None),
                make_entry("a.txt", false, false, Some(10)),
                make_entry("b.txt", false, false, Some(20)),
                make_entry("c.txt", false, false, Some(30)),
                make_entry("d.txt", false, false, Some(40)),
            ]),
        );

        // Cmd+Click toggles individual items and skips ".."
        tab.click_select_row(0, true, false);
        assert!(tab.selected_paths.is_empty());

        tab.click_select_row(1, true, false);
        tab.click_select_row(3, true, false);
        assert_eq!(tab.selected_paths.len(), 2);
        assert!(tab.selected_paths.contains(&PathBuf::from("/tmp/a.txt")));
        assert!(tab.selected_paths.contains(&PathBuf::from("/tmp/c.txt")));

        // Cmd+Click again deselects item 1
        tab.click_select_row(1, true, false);
        assert_eq!(tab.selected_paths.len(), 1);
        assert!(tab.selected_paths.contains(&PathBuf::from("/tmp/c.txt")));

        // Plain click clears selection and sets anchor at row 1 (a.txt)
        tab.click_select_row(1, false, false);
        assert!(tab.selected_paths.is_empty());
        assert_eq!(tab.cursor_index, 1);
        assert_eq!(tab.selection_anchor, Some(1));

        // Shift+Click at row 3 selects range 1..=3 (a.txt, b.txt, c.txt)
        tab.click_select_row(3, false, true);
        assert_eq!(tab.selected_paths.len(), 3);
        assert!(tab.selected_paths.contains(&PathBuf::from("/tmp/a.txt")));
        assert!(tab.selected_paths.contains(&PathBuf::from("/tmp/b.txt")));
        assert!(tab.selected_paths.contains(&PathBuf::from("/tmp/c.txt")));

        // Shift+Click backwards to row 0 selects 0..=1 skipping ".." -> only a.txt
        tab.click_select_row(0, false, true);
        assert_eq!(tab.selected_paths.len(), 1);
        assert!(tab.selected_paths.contains(&PathBuf::from("/tmp/a.txt")));
    }

    #[test]
    fn tab_lock_modes_prevent_close_and_track_locked_root() {
        let mut pane = PaneState::new(1, PathBuf::from("/tmp/root"));
        pane.open_new_tab(2);
        assert_eq!(pane.tabs.len(), 2);

        // Lock tab 0 strictly
        pane.tabs[0].set_lock_mode(TabLockMode::Locked);
        assert!(pane.tabs[0].is_locked());
        assert_eq!(pane.tabs[0].locked_root, Some(PathBuf::from("/tmp/root")));

        // Locked tab cannot be closed
        pane.close_tab(0, PathBuf::from("/tmp"));
        assert_eq!(pane.tabs.len(), 2);

        // Switch tab 1 to LockedAllowChange
        pane.tabs[1].set_lock_mode(TabLockMode::LockedAllowChange);
        assert!(pane.tabs[1].is_locked());
        assert_eq!(pane.tabs[1].locked_root, Some(PathBuf::from("/tmp/root")));
        pane.close_tab(1, PathBuf::from("/tmp"));
        assert_eq!(pane.tabs.len(), 2);

        // Unlock tab 1 -> now closable
        pane.tabs[1].set_lock_mode(TabLockMode::Unlocked);
        assert!(!pane.tabs[1].is_locked());
        assert_eq!(pane.tabs[1].locked_root, None);
        pane.close_tab(1, PathBuf::from("/tmp"));
        assert_eq!(pane.tabs.len(), 1);
    }

    #[test]
    fn history_back_and_forward_preserve_and_clear_branch() {
        let mut tab = TabState::new(1, PathBuf::from("/a"));
        assert!(!tab.can_go_back());
        assert!(!tab.can_go_forward());

        tab.apply_loaded_entries(PathBuf::from("/b"), Ok(vec![]));
        tab.apply_loaded_entries(PathBuf::from("/c"), Ok(vec![]));
        assert!(tab.can_go_back());
        assert!(!tab.can_go_forward());

        let back = tab.pop_history_back().unwrap();
        assert_eq!(back, PathBuf::from("/b"));
        tab.apply_loaded_entries(back, Ok(vec![]));
        assert_eq!(tab.current_path, PathBuf::from("/b"));
        assert!(tab.can_go_forward());
        assert!(tab.can_go_back());

        let fwd = tab.pop_history_forward().unwrap();
        assert_eq!(fwd, PathBuf::from("/c"));
        tab.apply_loaded_entries(fwd, Ok(vec![]));
        assert_eq!(tab.current_path, PathBuf::from("/c"));
        assert!(!tab.can_go_forward());

        // Going back then navigating to a new branch clears forward history.
        let back2 = tab.pop_history_back().unwrap();
        tab.apply_loaded_entries(back2, Ok(vec![]));
        assert!(tab.can_go_forward());
        tab.apply_loaded_entries(PathBuf::from("/d"), Ok(vec![]));
        assert!(!tab.can_go_forward());
        assert_eq!(tab.history, vec![PathBuf::from("/a"), PathBuf::from("/b")]);
    }
}

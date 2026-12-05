use crate::io::search::{SearchResultItem, SearchSummary};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// State for the bottom-docked recursive search panel.
pub struct SearchState {
    pub is_open: bool,
    pub active_search_id: u64,
    next_search_id: u64,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub is_running: bool,
    pub root_dir_input: String,
    pub query: String,
    pub case_sensitive: bool,
    pub include_hidden: bool,
    pub max_results: usize,
    pub results: Vec<SearchResultItem>,
    pub selected_index: Option<usize>,
    pub scroll_to_selected: bool,
    pub scanned_count: usize,
    pub hit_limit: bool,
    pub cancelled: bool,
    pub focus_query_requested: bool,
    pub results_focused: bool,
}

impl Default for SearchState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchState {
    pub fn new() -> Self {
        Self {
            is_open: false,
            active_search_id: 0,
            next_search_id: 1,
            cancel_flag: None,
            is_running: false,
            root_dir_input: String::new(),
            query: String::new(),
            case_sensitive: false,
            include_hidden: false,
            max_results: 5000,
            results: Vec::new(),
            selected_index: None,
            scroll_to_selected: false,
            scanned_count: 0,
            hit_limit: false,
            cancelled: false,
            focus_query_requested: false,
            results_focused: false,
        }
    }

    /// Cancels any previous search, resets result state, and returns `(search_id, cancel_flag)`.
    pub fn begin_search(&mut self) -> (u64, Arc<AtomicBool>) {
        self.cancel_active();
        let id = self.next_search_id;
        self.next_search_id += 1;
        let flag = Arc::new(AtomicBool::new(false));
        self.active_search_id = id;
        self.cancel_flag = Some(Arc::clone(&flag));
        self.is_running = true;
        self.results.clear();
        self.selected_index = None;
        self.scanned_count = 0;
        self.hit_limit = false;
        self.cancelled = false;
        (id, flag)
    }

    /// Signals cancellation to the currently running search, if any.
    pub fn cancel_active(&mut self) {
        if let Some(flag) = self.cancel_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.is_running = false;
    }

    /// Closes the search panel, cancelling any active search and clearing panel focus.
    pub fn close(&mut self) {
        self.cancel_active();
        self.is_open = false;
        self.results_focused = false;
        self.focus_query_requested = false;
    }

    /// Clears results and counters without closing the panel.
    pub fn clear_results(&mut self) {
        self.cancel_active();
        self.results.clear();
        self.selected_index = None;
        self.scanned_count = 0;
        self.hit_limit = false;
        self.cancelled = false;
    }

    /// Appends a streamed batch if `search_id` matches the active search.
    pub fn apply_batch(
        &mut self,
        search_id: u64,
        items: Vec<SearchResultItem>,
        scanned_count: usize,
    ) {
        if search_id != self.active_search_id {
            return;
        }
        self.scanned_count = scanned_count;
        self.results.extend(items);
        if self.selected_index.is_none() && !self.results.is_empty() {
            self.selected_index = Some(0);
        }
    }

    /// Marks the active search finished if `search_id` matches.
    pub fn apply_finished(&mut self, search_id: u64, summary: SearchSummary) {
        if search_id != self.active_search_id {
            return;
        }
        self.is_running = false;
        self.cancel_flag = None;
        self.scanned_count = summary.scanned_count;
        self.hit_limit = summary.hit_limit;
        self.cancelled = summary.cancelled;
    }

    /// Moves `selected_index` by `delta` within `results` and requests scroll.
    pub fn move_selection(&mut self, delta: isize) {
        let len = self.results.len();
        if len == 0 {
            self.selected_index = None;
            return;
        }
        let current = self.selected_index.unwrap_or(0);
        let max_idx = len - 1;
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current.saturating_add(delta as usize).min(max_idx)
        };
        self.selected_index = Some(next);
        self.scroll_to_selected = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::search::compute_jump_target;
    use crate::io::DirEntryInfo;
    use crate::state::pane::TabState;
    use std::path::PathBuf;

    #[test]
    fn jump_target_coordinates_pending_focus_with_async_dir_loaded() {
        let item = SearchResultItem {
            name: "target.rs".to_string(),
            path: PathBuf::from("/tmp/proj/src/target.rs"),
            relative_path: "src/target.rs".to_string(),
            is_dir: false,
            size: Some(42),
            modified: None,
        };
        let (target_dir, focus_path) = compute_jump_target(&item);
        assert_eq!(target_dir, PathBuf::from("/tmp/proj/src"));

        let mut tab = TabState::new(1, PathBuf::from("/tmp/proj"));
        tab.pending_focus_path = focus_path;
        tab.apply_loaded_entries(
            target_dir,
            Ok(vec![
                DirEntryInfo {
                    name: "alpha.rs".to_string(),
                    path: PathBuf::from("/tmp/proj/src/alpha.rs"),
                    is_dir: false,
                    is_symlink: false,
                    is_hidden: false,
                    size: Some(10),
                    modified: None,
                    metadata_error: None,
                },
                DirEntryInfo {
                    name: "target.rs".to_string(),
                    path: PathBuf::from("/tmp/proj/src/target.rs"),
                    is_dir: false,
                    is_symlink: false,
                    is_hidden: false,
                    size: Some(42),
                    modified: None,
                    metadata_error: None,
                },
            ]),
        );

        assert_eq!(tab.cursor_index, 1);
        assert!(tab.scroll_to_cursor);
        assert!(tab.pending_focus_path.is_none());

        // If pending_focus_path is missing after reload, safely falls back to 0 without panic
        tab.pending_focus_path = Some(PathBuf::from("/tmp/proj/src/deleted.rs"));
        tab.apply_loaded_entries(PathBuf::from("/tmp/proj/src"), Ok(vec![]));
        assert_eq!(tab.cursor_index, 0);
        assert!(tab.pending_focus_path.is_none());
    }
}

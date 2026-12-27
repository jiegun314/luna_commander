use crate::state::pane::{SortColumn, TabState};
use crate::state::persist::{
    AccentColor, Language, MAX_FILE_LIST_FONT_SIZE, MIN_FILE_LIST_FONT_SIZE,
};
use crate::state::AppState;

/// Unified user-facing actions shared across the Main Menu Bar, Icon Toolbar,
/// Bottom Function Key Bar, and keyboard shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppAction {
    QuickView,
    OpenExternal,
    CopyOrExtract,
    Move,
    Rename,
    MultiRename,
    TrashDelete,
    PermanentDelete,
    CreateFile,
    ClipboardCopyFiles,
    ClipboardCutFiles,
    ClipboardPasteFiles,
    RevealInSystemFileManager,
    Quit,
    SelectAll,
    DeselectAll,
    InvertSelection,
    OpenSearch,
    CreateDir,
    NewTab,
    CloseTab,
    SwapPanes,
    Refresh,
    HistoryBack,
    HistoryForward,
    OpenHotlist,
    OpenTerminal,
    OpenProperties,
    CalculateDirSizes,
    CreateArchive,
    GoParent,
    OpenFilter,
    ToggleHidden,
    ToggleTheme,
    SetAccentColor(AccentColor),
    SetLanguage(Language),
    ToggleSidebar,
    IncreaseFileListFontSize,
    DecreaseFileListFontSize,
    SortBy(SortColumn),
    ToggleConfirmTrash,
    ToggleAutoSilentUpdate,
    OpenPreviewSettings,
    TogglePreviewImage,
    TogglePreviewMarkdown,
    TogglePreviewAudio,
    TogglePreviewVideo,
    SaveWorkspaceNow,
    ResetColumnWidths,
    CopySelectedPathsToClipboard,
    OpenShortcutsHelp,
    CheckForUpdates,
    ApplyReadyUpdate,
    OpenAbout,
}

/// Single source of truth determining whether `action` is currently enabled.
pub fn can_execute_action(state: &AppState, action: AppAction, text_input_focused: bool) -> bool {
    let tab = state.active_pane().active_tab();
    let opp_in_archive = state
        .pane(state.active_side.opposite())
        .active_tab()
        .archive_location
        .is_some();
    let allowed = can_execute_for_tab(
        tab,
        opp_in_archive,
        state.modal.is_some(),
        text_input_focused,
        state.search.is_open && state.search.results_focused,
        action,
    );
    if !allowed {
        return false;
    }
    match action {
        AppAction::IncreaseFileListFontSize => {
            state.preferences.file_list_font_size < MAX_FILE_LIST_FONT_SIZE
        }
        AppAction::DecreaseFileListFontSize => {
            state.preferences.file_list_font_size > MIN_FILE_LIST_FONT_SIZE
        }
        AppAction::ApplyReadyUpdate => {
            matches!(state.update_status, crate::state::UpdateStatus::ReadyToInstall(_))
        }
        _ => true,
    }
}

/// Evaluates `AppAction` availability against a specific pane tab (used by both
/// global `can_execute_action` and per-row context menus).
pub fn can_execute_for_tab(
    tab: &TabState,
    opp_in_archive: bool,
    modal_open: bool,
    text_input_focused: bool,
    search_results_focused: bool,
    action: AppAction,
) -> bool {
    if modal_open || text_input_focused || search_results_focused {
        return false;
    }

    let in_archive = tab.archive_location.is_some();
    let has_targets = !tab.collect_target_paths().is_empty();
    let cursor_is_regular_file = tab
        .cursor_entry()
        .is_some_and(|e| !e.is_dir && e.name != "..");
    let cursor_is_non_parent = tab.cursor_entry().is_some_and(|e| e.name != "..");

    match action {
        AppAction::QuickView
        | AppAction::Quit
        | AppAction::SelectAll
        | AppAction::DeselectAll
        | AppAction::InvertSelection
        | AppAction::OpenSearch
        | AppAction::OpenHotlist
        | AppAction::NewTab
        | AppAction::CloseTab
        | AppAction::Refresh
        | AppAction::OpenFilter
        | AppAction::ToggleHidden
        | AppAction::ToggleTheme
        | AppAction::SetAccentColor(_)
        | AppAction::SetLanguage(_)
        | AppAction::ToggleSidebar
        | AppAction::SortBy(_)
        | AppAction::ToggleConfirmTrash
        | AppAction::ToggleAutoSilentUpdate
        | AppAction::OpenPreviewSettings
        | AppAction::TogglePreviewImage
        | AppAction::TogglePreviewMarkdown
        | AppAction::TogglePreviewAudio
        | AppAction::TogglePreviewVideo
        | AppAction::SaveWorkspaceNow
        | AppAction::ResetColumnWidths
        | AppAction::OpenShortcutsHelp
        | AppAction::CheckForUpdates
        | AppAction::ApplyReadyUpdate
        | AppAction::OpenAbout
        | AppAction::IncreaseFileListFontSize
        | AppAction::DecreaseFileListFontSize => true,
        AppAction::GoParent => in_archive || tab.current_path.parent().is_some(),
        AppAction::HistoryBack => tab.can_go_back(),
        AppAction::HistoryForward => tab.can_go_forward(),
        AppAction::OpenTerminal => !in_archive,
        AppAction::OpenProperties => !in_archive && cursor_is_non_parent,
        AppAction::CalculateDirSizes => !in_archive && has_targets,
        AppAction::CreateArchive => !in_archive && has_targets,
        AppAction::RevealInSystemFileManager => !in_archive,
        AppAction::SwapPanes => !in_archive && !opp_in_archive,
        AppAction::OpenExternal => !in_archive && cursor_is_regular_file,
        AppAction::CopyOrExtract => has_targets && !opp_in_archive,
        AppAction::CopySelectedPathsToClipboard => has_targets,
        AppAction::Move => !in_archive && has_targets && !opp_in_archive,
        AppAction::Rename => {
            !in_archive && cursor_is_non_parent && tab.selected_paths.len() <= 1
        }
        AppAction::MultiRename
        | AppAction::TrashDelete
        | AppAction::PermanentDelete
        | AppAction::ClipboardCopyFiles
        | AppAction::ClipboardCutFiles => !in_archive && has_targets,
        AppAction::CreateDir | AppAction::CreateFile | AppAction::ClipboardPasteFiles => {
            !in_archive
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::archive::ArchiveLocation;
    use crate::io::DirEntryInfo;
    use crate::state::{ActiveModal, PaneSide};
    use std::path::PathBuf;
    use tempfile::TempDir;

    fn make_entry(dir: &std::path::Path, name: &str, is_dir: bool) -> DirEntryInfo {
        DirEntryInfo {
            name: name.to_string(),
            path: dir.join(name),
            is_dir,
            is_symlink: false,
            is_hidden: false,
            size: if is_dir { None } else { Some(16) },
            modified: None,
            metadata_error: None,
        }
    }

    #[test]
    fn can_execute_action_respects_modals_text_focus_parent_and_archive_mode() {
        let dir_l = TempDir::new().expect("left");
        let dir_r = TempDir::new().expect("right");
        let mut state = AppState::new(dir_l.path().to_path_buf(), dir_r.path().to_path_buf());

        state.left_pane.active_tab_mut().apply_loaded_entries(
            dir_l.path().to_path_buf(),
            Ok(vec![
                make_entry(dir_l.path(), "..", true),
                make_entry(dir_l.path(), "note.txt", false),
            ]),
        );

        // Cursor at 0 ("..") -> Copy/Move/Delete/Open/Rename/MultiRename disabled
        assert!(can_execute_action(&state, AppAction::QuickView, false));
        assert!(can_execute_action(&state, AppAction::CreateDir, false));
        assert!(!can_execute_action(&state, AppAction::OpenExternal, false));
        assert!(!can_execute_action(&state, AppAction::CopyOrExtract, false));
        assert!(!can_execute_action(&state, AppAction::Move, false));
        assert!(!can_execute_action(&state, AppAction::TrashDelete, false));
        assert!(!can_execute_action(&state, AppAction::Rename, false));
        assert!(!can_execute_action(&state, AppAction::MultiRename, false));

        // Cursor at 1 ("note.txt") -> all enabled
        state.left_pane.active_tab_mut().set_cursor(1, false);
        for act in [
            AppAction::QuickView,
            AppAction::OpenExternal,
            AppAction::CopyOrExtract,
            AppAction::Move,
            AppAction::Rename,
            AppAction::MultiRename,
            AppAction::CreateDir,
            AppAction::TrashDelete,
            AppAction::SwapPanes,
        ] {
            assert!(can_execute_action(&state, act, false), "expected {act:?} enabled");
        }

        // Text input focused -> all disabled
        for act in [
            AppAction::QuickView,
            AppAction::OpenExternal,
            AppAction::CopyOrExtract,
            AppAction::Move,
            AppAction::CreateDir,
            AppAction::TrashDelete,
            AppAction::InvertSelection,
        ] {
            assert!(!can_execute_action(&state, act, true));
        }

        // Modal open -> all disabled
        state.modal = Some(ActiveModal::Mkdir {
            pane: PaneSide::Left,
            tab_id: 1,
            parent_dir: dir_l.path().to_path_buf(),
            input: String::new(),
            error: None,
            just_opened: false,
        });
        assert!(!can_execute_action(&state, AppAction::CopyOrExtract, false));
        assert!(!can_execute_action(&state, AppAction::CreateDir, false));
        state.modal = None;

        // Archive read-only mode -> F5 Extract enabled, write/swap ops disabled
        state.left_pane.active_tab_mut().archive_location = Some(ArchiveLocation {
            archive_path: dir_l.path().join("test.zip"),
            inner_dir: String::new(),
        });
        assert!(can_execute_action(&state, AppAction::CopyOrExtract, false));
        assert!(!can_execute_action(&state, AppAction::OpenExternal, false));
        assert!(!can_execute_action(&state, AppAction::Move, false));
        assert!(!can_execute_action(&state, AppAction::CreateDir, false));
        assert!(!can_execute_action(&state, AppAction::TrashDelete, false));
        assert!(!can_execute_action(&state, AppAction::SwapPanes, false));
    }

    #[test]
    fn invert_selection_excludes_parent_and_swap_panes_exchanges_paths() {
        let dir_l = TempDir::new().expect("left");
        let dir_r = TempDir::new().expect("right");
        let mut state = AppState::new(dir_l.path().to_path_buf(), dir_r.path().to_path_buf());

        state.left_pane.active_tab_mut().apply_loaded_entries(
            dir_l.path().to_path_buf(),
            Ok(vec![
                make_entry(dir_l.path(), "..", true),
                make_entry(dir_l.path(), "a.txt", false),
                make_entry(dir_l.path(), "b.txt", false),
            ]),
        );

        let left_tab = state.left_pane.active_tab_mut();
        left_tab.selected_paths.insert(dir_l.path().join("a.txt"));
        left_tab.invert_selection();
        assert!(!left_tab.selected_paths.contains(&dir_l.path().join("..")));
        assert!(!left_tab.selected_paths.contains(&dir_l.path().join("a.txt")));
        assert!(left_tab.selected_paths.contains(&dir_l.path().join("b.txt")));

        let swapped = state.swap_pane_paths().expect("swap should succeed");
        assert_eq!(swapped.0 .1, dir_r.path().to_path_buf());
        assert_eq!(swapped.1 .1, dir_l.path().to_path_buf());
    }

    #[test]
    fn switching_active_side_changes_action_target_pane() {
        let dir_l = TempDir::new().expect("left");
        let dir_r = TempDir::new().expect("right");
        let mut state = AppState::new(dir_l.path().to_path_buf(), dir_r.path().to_path_buf());

        state.left_pane.active_tab_mut().apply_loaded_entries(
            dir_l.path().to_path_buf(),
            Ok(vec![make_entry(dir_l.path(), "..", true)]),
        );
        state.right_pane.active_tab_mut().apply_loaded_entries(
            dir_r.path().to_path_buf(),
            Ok(vec![make_entry(dir_r.path(), "right_file.txt", false)]),
        );

        assert_eq!(state.active_side, PaneSide::Left);
        assert!(!can_execute_action(&state, AppAction::TrashDelete, false));

        state.toggle_active_side();
        assert_eq!(state.active_side, PaneSide::Right);
        assert!(can_execute_action(&state, AppAction::TrashDelete, false));
        assert_eq!(
            state.active_pane().active_tab().collect_target_paths(),
            vec![dir_r.path().join("right_file.txt")]
        );
    }

    #[test]
    fn multi_selection_disables_single_rename_but_enables_batch_and_copy_path() {
        let dir_l = TempDir::new().expect("left");
        let dir_r = TempDir::new().expect("right");
        let mut state = AppState::new(dir_l.path().to_path_buf(), dir_r.path().to_path_buf());

        state.left_pane.active_tab_mut().apply_loaded_entries(
            dir_l.path().to_path_buf(),
            Ok(vec![
                make_entry(dir_l.path(), "a.txt", false),
                make_entry(dir_l.path(), "b.txt", false),
            ]),
        );

        let tab = state.left_pane.active_tab_mut();
        tab.selected_paths.insert(dir_l.path().join("a.txt"));
        tab.selected_paths.insert(dir_l.path().join("b.txt"));

        assert!(!can_execute_action(&state, AppAction::Rename, false));
        assert!(can_execute_action(&state, AppAction::MultiRename, false));
        assert!(can_execute_action(&state, AppAction::CopyOrExtract, false));
        assert!(can_execute_action(&state, AppAction::Move, false));
        assert!(can_execute_action(&state, AppAction::TrashDelete, false));
        assert!(can_execute_action(
            &state,
            AppAction::CopySelectedPathsToClipboard,
            false
        ));
    }

    #[test]
    fn root_dir_disables_go_parent_and_parent_entry_blocks_write_actions() {
        let dir_r = TempDir::new().expect("right");
        let root_path = PathBuf::from("/");
        let mut state = AppState::new(root_path.clone(), dir_r.path().to_path_buf());
        state.left_pane.active_tab_mut().apply_loaded_entries(
            root_path,
            Ok(vec![DirEntryInfo {
                name: "..".to_string(),
                path: PathBuf::from("/"),
                is_dir: true,
                is_symlink: false,
                is_hidden: false,
                size: None,
                modified: None,
                metadata_error: None,
            }]),
        );

        assert!(!can_execute_action(&state, AppAction::GoParent, false));
        for write_act in [
            AppAction::CopyOrExtract,
            AppAction::Move,
            AppAction::Rename,
            AppAction::MultiRename,
            AppAction::TrashDelete,
            AppAction::OpenExternal,
        ] {
            assert!(
                !can_execute_action(&state, write_act, false),
                "expected {write_act:?} disabled on '..'"
            );
        }
    }
}

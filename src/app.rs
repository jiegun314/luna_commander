use crate::io::archive::is_supported_archive;
use crate::io::ops::{validate_entry_name, validate_transfer_paths};
use crate::io::preview::{
    PreviewContent, is_supported_image_extension, probe_ffmpeg_status,
};
use crate::io::rename::{build_rename_plan, RenameOptions, RenameTarget};
use crate::io::search::compute_jump_target;
use crate::io::updater::CURRENT_VERSION;
use crate::io::worker::IoWorker;
use crate::io::platform::NativeDragOutcome;
use crate::io::{platform, IoCommand, IoEvent, TransferMode};
use crate::state::actions::{can_execute_action, AppAction};
use crate::state::pane::{SortColumn, TabLockMode, TabState};
use crate::state::persist::{
    default_config_dir, load_state_from_dir, save_state_to_dir, snapshot_from_app_state,
    ColumnWidths, PersistenceDebouncer, ThemeMode, MAX_FILE_LIST_FONT_SIZE,
    MIN_FILE_LIST_FONT_SIZE,
};
use crate::state::tasks::TaskKind;
use crate::state::{
    collect_dropped_paths, is_app_launch_candidate, is_pointer_leaving_window,
    resolve_clipboard_paste, ActiveModal, AppState, DragDropState, InlineRenameState, PaneSide,
    PendingInlineRename, UpdateStatus,
};
use crate::ui::dialogs::{render_modal, DialogAction};
use crate::ui::function_bar::render_function_key_bar;
use crate::ui::menu_bar::{render_icon_toolbar, render_main_menu_bar};
use crate::ui::pane_view::{
    format_bytes, render_drag_overlay, render_pane, PaneRenderConfig, PaneViewAction,
};
use crate::ui::preview_panel::{PreviewPanelAction, render_preview_panel};
use crate::ui::search_panel::{parse_search_root, render_search_panel, SearchPanelAction};
use crate::ui::shortcuts::{collect_shortcuts, ShortcutAction};
use crate::ui::sidebar::{render_sidebar, SidebarAction};
use crate::ui::theme::apply_theme;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

/// Top-level `eframe::App` coordinating state, background I/O, shortcuts, and dual-pane UI.
pub struct FileManagerApp {
    state: AppState,
    worker: IoWorker,
    config_dir: Option<PathBuf>,
    debouncer: PersistenceDebouncer,
    last_watched_dirs: HashSet<PathBuf>,
    deferred_watch_dirs: HashSet<PathBuf>,
    thumbnail_textures: std::collections::HashMap<PathBuf, (egui::TextureHandle, egui::Vec2)>,
    thumbnail_requested: HashSet<PathBuf>,
}

impl FileManagerApp {
    /// Initializes app state, loads persisted config safely, spawns background workers,
    /// and queues initial directory reads for all restored tabs.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let worker = IoWorker::spawn(cc.egui_ctx.clone());
        let (fallback_left, fallback_right) = platform::default_start_dirs();
        let config_dir = default_config_dir();

        let state = if let Some(ref dir) = config_dir {
            let (persisted, warning) = load_state_from_dir(dir, &fallback_left, &fallback_right);
            AppState::from_persisted(&persisted, warning)
        } else {
            AppState::new(fallback_left, fallback_right)
        };
        apply_theme(
            &cc.egui_ctx,
            state.preferences.theme_mode,
            state.preferences.accent_color,
        );
        crate::ui::i18n::set_current_language(&cc.egui_ctx, state.preferences.language);

        let last_watched_dirs = state.collect_watched_dirs();
        worker.send(IoCommand::SyncWatchedDirs {
            dirs: last_watched_dirs.clone(),
        });

        for side in [PaneSide::Left, PaneSide::Right] {
            for tab in &state.pane(side).tabs {
                worker.send(IoCommand::ReadDir {
                    pane: side,
                    tab_id: tab.id,
                    path: tab.current_path.clone(),
                });
            }
        }
        worker.send(IoCommand::ReadNetworkInfo);

        Self {
            state,
            worker,
            config_dir,
            debouncer: PersistenceDebouncer::new(SAVE_DEBOUNCE),
            last_watched_dirs,
            deferred_watch_dirs: HashSet::new(),
            thumbnail_textures: std::collections::HashMap::new(),
            thumbnail_requested: HashSet::new(),
        }
    }

    fn mark_state_dirty(&mut self) {
        if self.config_dir.is_some() {
            self.debouncer.mark_dirty(Instant::now());
        }
    }

    fn flush_debounced_save(&mut self) {
        if let Some(ref dir) = self.config_dir
            && self.debouncer.take_if_ready(Instant::now())
        {
            let snapshot = snapshot_from_app_state(&self.state);
            self.worker.send(IoCommand::SaveAppState {
                config_dir: dir.clone(),
                snapshot,
            });
        }
    }

    fn drain_worker_events(&mut self, ctx: &egui::Context) {
        while let Some(event) = self.worker.try_recv() {
            match event {
                IoEvent::DirLoaded {
                    pane,
                    tab_id,
                    path,
                    result,
                    disk_space,
                } => {
                    if let Some(tab) = self.state.pane_mut(pane).tab_by_id_mut(tab_id) {
                        tab.apply_loaded_entries(path, result);
                        tab.disk_space = disk_space;
                    }
                }
                IoEvent::PathResolved {
                    pane,
                    tab_id,
                    result,
                } => match result {
                    Ok((target_dir, focus_path)) => {
                        if let Some(tab) = self.state.pane_mut(pane).tab_by_id_mut(tab_id) {
                            tab.pending_focus_path = focus_path;
                        }
                        self.navigate_to(pane, target_dir);
                    }
                    Err(message) => {
                        self.state.status_message = Some(message);
                    }
                },
                IoEvent::CreateDirFinished {
                    pane,
                    tab_id,
                    parent_dir,
                    result,
                }
                | IoEvent::RenameFinished {
                    pane,
                    tab_id,
                    parent_dir,
                    result,
                } => match result {
                    Ok(target_path) => {
                        if let Some(tab) = self.state.pane_mut(pane).tab_by_id_mut(tab_id) {
                            tab.pending_focus_path = Some(target_path);
                            tab.is_loading = true;
                        }
                        self.worker.send(IoCommand::ReadDir {
                            pane,
                            tab_id,
                            path: parent_dir,
                        });
                    }
                    Err(message) => {
                        self.state.status_message = Some(message);
                    }
                },
                IoEvent::TaskProgress {
                    task_id,
                    completed,
                    total,
                    bytes_done,
                    bytes_total,
                    current_item,
                } => {
                    self.state.tasks.update_progress(
                        task_id,
                        completed,
                        total,
                        bytes_done,
                        bytes_total,
                        current_item,
                    );
                }
                IoEvent::TaskConflict { task_id, conflict } => {
                    if self.state.modal.is_none() {
                        let rename_input = conflict.suggested_name.clone();
                        self.state.modal = Some(ActiveModal::Conflict {
                            task_id,
                            conflict,
                            rename_input,
                            rename_mode: false,
                            error: None,
                            just_opened: true,
                        });
                    } else {
                        self.state.conflict_queue.push_back((task_id, conflict));
                    }
                }
                IoEvent::TransferFinished {
                    task_id,
                    source_pane,
                    source_tab_id,
                    source_dir,
                    target_dir,
                    summary,
                } => {
                    self.state.tasks.remove(task_id);
                    if summary.mode == TransferMode::Move {
                        if let Some(tab) =
                            self.state.pane_mut(source_pane).tab_by_id_mut(source_tab_id)
                        {
                            tab.remove_selected_paths(&summary.succeeded);
                        }
                        if !summary.succeeded.is_empty()
                            && let Some(ref mut clip) = self.state.file_clipboard
                            && clip.is_cut
                        {
                            let moved: HashSet<&PathBuf> = summary.succeeded.iter().collect();
                            clip.paths.retain(|p| !moved.contains(p));
                            if clip.paths.is_empty() {
                                self.state.file_clipboard = None;
                            }
                        }
                    }

                    // Refresh source, all moved-item parent dirs, and destination panes.
                    let mut dirty_dirs: HashSet<PathBuf> = HashSet::new();
                    dirty_dirs.insert(source_dir.clone());
                    dirty_dirs.insert(target_dir.clone());
                    if summary.mode == TransferMode::Move {
                        for p in &summary.succeeded {
                            if let Some(parent) = p.parent() {
                                dirty_dirs.insert(parent.to_path_buf());
                            }
                        }
                    }
                    for side in [PaneSide::Left, PaneSide::Right] {
                        let tab = self.state.pane_mut(side).active_tab_mut();
                        if dirty_dirs.contains(&tab.current_path) {
                            tab.is_loading = true;
                            let tab_id = tab.id;
                            let path = tab.current_path.clone();
                            self.worker.send(IoCommand::ReadDir {
                                pane: side,
                                tab_id,
                                path,
                            });
                        }
                    }

                    if !summary.failed.is_empty() || summary.cancelled {
                        let verb = if summary.mode == TransferMode::Move {
                            "Move"
                        } else {
                            "Copy"
                        };
                        let mut parts = Vec::new();
                        if summary.cancelled {
                            parts.push(format!(
                                "{verb} cancelled ({} completed).",
                                summary.succeeded.len()
                            ));
                        }
                        if !summary.failed.is_empty() {
                            parts.push(format!(
                                "{} item(s) failed: {}",
                                summary.failed.len(),
                                summary.failed[0].1
                            ));
                        }
                        self.state.status_message = Some(parts.join(" "));
                    }
                }
                IoEvent::TrashFinished {
                    task_id,
                    pane,
                    tab_id,
                    source_dir,
                    summary,
                } => {
                    self.state.tasks.remove(task_id);
                    if let Some(tab) = self.state.pane_mut(pane).tab_by_id_mut(tab_id) {
                        tab.remove_selected_paths(&summary.succeeded);
                        tab.is_loading = true;
                    }
                    self.worker.send(IoCommand::ReadDir {
                        pane,
                        tab_id,
                        path: source_dir.clone(),
                    });

                    // Also refresh the opposite pane if it is currently viewing the same directory.
                    let opp = pane.opposite();
                    let opp_tab = self.state.pane_mut(opp).active_tab_mut();
                    if opp_tab.current_path == source_dir {
                        opp_tab.remove_selected_paths(&summary.succeeded);
                        opp_tab.is_loading = true;
                        let opp_tab_id = opp_tab.id;
                        self.worker.send(IoCommand::ReadDir {
                            pane: opp,
                            tab_id: opp_tab_id,
                            path: source_dir,
                        });
                    }

                    if !summary.failed.is_empty() || summary.cancelled {
                        let mut parts = Vec::new();
                        if summary.cancelled {
                            parts.push(format!(
                                "Trash cancelled ({} moved).",
                                summary.succeeded.len()
                            ));
                        }
                        if !summary.failed.is_empty() {
                            let first_err = &summary.failed[0].1;
                            parts.push(format!(
                                "{} item(s) failed to move to Trash: {first_err}",
                                summary.failed.len()
                            ));
                        }
                        self.state.status_message = Some(parts.join(" "));
                    }
                }
                IoEvent::ActionError { message } => {
                    self.state.status_message = Some(message);
                }
                IoEvent::NetworkInfoLoaded(info) => {
                    self.state.network_info = Some(info);
                }
                IoEvent::AppIconLoaded { path, icon } => {
                    if let Some(rgba) = icon {
                        let color_img = egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width, rgba.height],
                            &rgba.rgba,
                        );
                        let tex = ctx.load_texture(
                            format!("quick_app_icon:{}", path.display()),
                            color_img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.state.sidebar.quick_app_icons.insert(path, Some(tex));
                    } else {
                        self.state.sidebar.quick_app_icons.insert(path, None);
                    }
                }
                IoEvent::PropertiesLoaded { request_id, result } => {
                    if let Some(ActiveModal::Properties {
                        request_id: active_id,
                        properties,
                        ..
                    }) = &mut self.state.modal
                        && *active_id == request_id
                    {
                        *properties = Some(result);
                    }
                }
                IoEvent::DirSizesCalculated {
                    pane,
                    tab_id,
                    sizes,
                } => {
                    if let Some(tab) = self.state.pane_mut(pane).tab_by_id_mut(tab_id) {
                        let prev_cursor = tab.cursor_entry().map(|e| e.path.clone());
                        for (dir_path, bytes) in &sizes {
                            if let Some(entry) = tab.entries.iter_mut().find(|e| &e.path == dir_path)
                            {
                                entry.size = Some(*bytes);
                            }
                        }
                        if !sizes.is_empty() {
                            if tab.sort_order.column == SortColumn::Size {
                                crate::io::dir::sort_entries(
                                    &mut tab.entries,
                                    tab.sort_order.column,
                                    tab.sort_order.ascending,
                                );
                                tab.rebuild_visible_indices();
                                if let Some(prev) = prev_cursor
                                    && let Some(row) = tab
                                        .visible_indices
                                        .iter()
                                        .position(|&idx| tab.entries[idx].path == prev)
                                {
                                    tab.cursor_index = row;
                                }
                            }
                            self.state.status_message =
                                Some(format!("已计算 {} 个文件夹大小", sizes.len()));
                        }
                    }
                }
                IoEvent::CreateArchiveFinished {
                    task_id,
                    output_dir,
                    result,
                } => {
                    self.state.tasks.remove(task_id);
                    match result {
                        Ok(summary) => {
                            let mut set = HashSet::new();
                            set.insert(output_dir);
                            self.refresh_tabs_for_dirs(&set);
                            if summary.cancelled {
                                self.state.status_message = Some("打包压缩已取消".to_string());
                            } else if !summary.failed.is_empty() {
                                self.state.status_message = Some(format!(
                                    "打包完成（{} 项成功，{} 项失败）",
                                    summary.archived_count,
                                    summary.failed.len()
                                ));
                            } else {
                                let name = summary
                                    .output_path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                self.state.status_message =
                                    Some(format!("已创建压缩包: {name}（{} 项）", summary.archived_count));
                            }
                        }
                        Err(err) => {
                            self.state.status_message = Some(err);
                        }
                    }
                }
                IoEvent::SearchBatch {
                    search_id,
                    items,
                    scanned_count,
                } => {
                    self.state
                        .search
                        .apply_batch(search_id, items, scanned_count);
                }
                IoEvent::SearchFinished { search_id, summary } => {
                    self.state.search.apply_finished(search_id, summary);
                }
                IoEvent::WatchedDirsChanged { dirs } => {
                    if !self.state.tasks.is_empty() {
                        self.deferred_watch_dirs.extend(dirs);
                    } else {
                        let changed: HashSet<PathBuf> = dirs.into_iter().collect();
                        self.refresh_tabs_for_dirs(&changed);
                    }
                }
                IoEvent::ThumbnailLoaded { path, image } => {
                    if let Some((w, h, rgba)) = image {
                        if self.thumbnail_textures.len() >= 256
                            && let Some(oldest) = self.thumbnail_textures.keys().next().cloned()
                        {
                            self.thumbnail_textures.remove(&oldest);
                            self.thumbnail_requested.remove(&oldest);
                        }
                        let color_img = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &rgba,
                        );
                        let handle = ctx.load_texture(
                            format!("thumb:{}", path.display()),
                            color_img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.thumbnail_textures
                            .insert(path, (handle, egui::vec2(w as f32, h as f32)));
                    }
                }
                IoEvent::PreviewLoaded {
                    request_id,
                    path,
                    content,
                } => {
                    let applied = self.state.preview.apply_loaded_with_settings(
                        request_id,
                        path,
                        content,
                        &self.state.preview_settings,
                    );
                    if applied
                        && self.state.preview_settings.video_auto_play
                        && matches!(
                            self.state.preview.content,
                            PreviewContent::Video {
                                ffmpeg_available: true,
                                ..
                            }
                        )
                        && let Some((params, cancel_flag, frame_slot)) = self
                            .state
                            .preview
                            .start_video_session_with_settings(0, &self.state.preview_settings)
                    {
                        self.worker.send(IoCommand::StartVideoPlayback {
                            params,
                            cancel_flag,
                            frame_slot,
                        });
                    }
                }
                IoEvent::VideoPlaybackFinished { session_id, error } => {
                    self.state
                        .preview
                        .on_video_playback_finished(session_id, error);
                }
                IoEvent::BatchRenameFinished {
                    pane,
                    tab_id,
                    parent_dir,
                    summary,
                } => {
                    if let Some(tab) = self.state.pane_mut(pane).tab_by_id_mut(tab_id) {
                        tab.remove_selected_paths(&summary.vacated_sources);
                        if let Some(first_new) = summary.succeeded.first() {
                            tab.pending_focus_path = Some(first_new.clone());
                        }
                        tab.is_loading = true;
                    }
                    self.worker.send(IoCommand::ReadDir {
                        pane,
                        tab_id,
                        path: parent_dir.clone(),
                    });

                    let opp = pane.opposite();
                    let opp_tab = self.state.pane_mut(opp).active_tab_mut();
                    if opp_tab.current_path == parent_dir {
                        opp_tab.remove_selected_paths(&summary.vacated_sources);
                        opp_tab.is_loading = true;
                        let opp_id = opp_tab.id;
                        self.worker.send(IoCommand::ReadDir {
                            pane: opp,
                            tab_id: opp_id,
                            path: parent_dir,
                        });
                    }

                    if !summary.failed.is_empty() || summary.rolled_back || summary.cancelled {
                        let mut parts = Vec::new();
                        if summary.rolled_back {
                            parts.push("Batch rename rolled back.".to_string());
                        }
                        if summary.cancelled {
                            parts.push("Batch rename cancelled.".to_string());
                        }
                        if !summary.failed.is_empty() {
                            parts.push(format!(
                                "{} item(s) failed: {}",
                                summary.failed.len(),
                                summary.failed[0].1
                            ));
                        }
                        self.state.status_message = Some(parts.join(" "));
                    }
                }
                IoEvent::ArchiveDirLoaded {
                    pane,
                    tab_id,
                    archive_path,
                    inner_dir,
                    result,
                    disk_space,
                } => {
                    if let Some(tab) = self.state.pane_mut(pane).tab_by_id_mut(tab_id) {
                        tab.apply_archive_entries(archive_path, inner_dir, result);
                        tab.disk_space = disk_space;
                    }
                }
                IoEvent::ExtractFinished {
                    task_id,
                    dest_dir,
                    summary,
                } => {
                    self.state.tasks.remove(task_id);
                    let mut set = HashSet::new();
                    set.insert(dest_dir);
                    self.refresh_tabs_for_dirs(&set);

                    if !summary.rejected_unsafe.is_empty()
                        || !summary.failed.is_empty()
                        || summary.cancelled
                    {
                        let mut parts = Vec::new();
                        if summary.cancelled {
                            parts.push(format!(
                                "Extraction cancelled ({} extracted).",
                                summary.extracted_count
                            ));
                        }
                        if !summary.rejected_unsafe.is_empty() {
                            parts.push(format!(
                                "Blocked {} unsafe Zip Slip path(s).",
                                summary.rejected_unsafe.len()
                            ));
                        }
                        if !summary.failed.is_empty() {
                            parts.push(format!(
                                "{} item(s) failed: {}",
                                summary.failed.len(),
                                summary.failed[0].1
                            ));
                        }
                        self.state.status_message = Some(parts.join(" "));
                    }
                }
                IoEvent::UpdateCheckFinished { result } => {
                    self.state.update_status = match result {
                        Ok(Some(info)) => UpdateStatus::Available(info),
                        Ok(None) => UpdateStatus::UpToDate {
                            checked_version: CURRENT_VERSION.to_string(),
                        },
                        Err(err) => UpdateStatus::Error(err),
                    };
                }
                IoEvent::UpdateDownloadProgress { downloaded, total } => {
                    self.state.update_status = UpdateStatus::Downloading { downloaded, total };
                }
                IoEvent::UpdateExtracting { version } => {
                    self.state.update_status = UpdateStatus::Extracting { version };
                }
                IoEvent::UpdateDownloadFinished { result } => {
                    self.state.update_cancel = None;
                    self.state.auto_restart_on_stage = false;
                    self.state.update_status = match result {
                        Ok(path) => UpdateStatus::Downloaded(path),
                        Err(err) => UpdateStatus::Error(err),
                    };
                }
                IoEvent::UpdateStageFinished { result } => {
                    self.state.update_cancel = None;
                    let restart_now = std::mem::take(&mut self.state.auto_restart_on_stage);
                    match result {
                        Ok(prepared) => {
                            if self.state.install_target.can_install_silently_on_exit() {
                                self.state.pending_silent_install = Some(prepared.clone());
                            }
                            self.state.update_status =
                                UpdateStatus::ReadyToInstall(prepared.clone());
                            if restart_now {
                                self.state.pending_immediate_restart = Some(prepared);
                            }
                        }
                        Err(err) => {
                            self.state.update_status = UpdateStatus::Error(err);
                        }
                    }
                }
                IoEvent::SilentUpdateStaged { result } => {
                    if let Ok(Some(prepared)) = result {
                        if self.state.install_target.can_install_silently_on_exit() {
                            self.state.pending_silent_install = Some(prepared.clone());
                        }
                        if self.state.install_target.can_install_interactively() {
                            self.state.update_status = UpdateStatus::ReadyToInstall(prepared);
                        } else {
                            self.state.update_status =
                                UpdateStatus::Downloaded(prepared.archive_path);
                        }
                    }
                }
            }
        }

        if self.state.tasks.is_empty() && !self.deferred_watch_dirs.is_empty() {
            let deferred = std::mem::take(&mut self.deferred_watch_dirs);
            self.refresh_tabs_for_dirs(&deferred);
        }
    }

    fn refresh_tabs_for_dirs(&self, changed: &HashSet<PathBuf>) {
        for side in [PaneSide::Left, PaneSide::Right] {
            for tab in &self.state.pane(side).tabs {
                if !tab.is_loading && changed.contains(&tab.current_path) {
                    self.worker.send(IoCommand::ReadDir {
                        pane: side,
                        tab_id: tab.id,
                        path: tab.current_path.clone(),
                    });
                }
            }
        }
    }

    fn sync_watched_dirs(&mut self) {
        let desired = self.state.collect_watched_dirs();
        if desired != self.last_watched_dirs {
            self.last_watched_dirs = desired.clone();
            self.worker.send(IoCommand::SyncWatchedDirs { dirs: desired });
        }
    }

    fn handle_shortcut(
        &mut self,
        action: ShortcutAction,
        text_input_focused: bool,
        ctx: &egui::Context,
    ) {
        let side = self.state.active_side;
        match action {
            ShortcutAction::SwitchPane => {
                self.state.toggle_active_side();
                self.mark_state_dirty();
            }
            ShortcutAction::MoveCursor(delta) => {
                self.state
                    .active_pane_mut()
                    .active_tab_mut()
                    .move_cursor(delta);
            }
            ShortcutAction::PageUp => {
                self.state
                    .active_pane_mut()
                    .active_tab_mut()
                    .move_cursor(-15);
            }
            ShortcutAction::PageDown => {
                self.state
                    .active_pane_mut()
                    .active_tab_mut()
                    .move_cursor(15);
            }
            ShortcutAction::Home => {
                self.state
                    .active_pane_mut()
                    .active_tab_mut()
                    .set_cursor(0, true);
            }
            ShortcutAction::End => {
                let tab = self.state.active_pane_mut().active_tab_mut();
                let last = tab.visible_len().saturating_sub(1);
                tab.set_cursor(last, true);
            }
            ShortcutAction::ToggleSelectAndAdvance => {
                self.state
                    .active_pane_mut()
                    .active_tab_mut()
                    .toggle_select_and_advance();
            }
            ShortcutAction::SelectAll => {
                self.dispatch_app_action(AppAction::SelectAll, text_input_focused, ctx);
            }
            ShortcutAction::EnterSelected => {
                let row = self.state.active_pane().active_tab().cursor_index;
                self.open_row(side, row);
            }
            ShortcutAction::GoParent => {
                self.dispatch_app_action(AppAction::GoParent, text_input_focused, ctx);
            }
            ShortcutAction::RefreshActive => {
                self.dispatch_app_action(AppAction::Refresh, text_input_focused, ctx);
            }
            ShortcutAction::OpenRename => {
                self.dispatch_app_action(AppAction::Rename, text_input_focused, ctx);
            }
            ShortcutAction::App(app_action) => {
                self.dispatch_app_action(app_action, text_input_focused, ctx);
            }
            ShortcutAction::OpenSearch => {
                self.dispatch_app_action(AppAction::OpenSearch, text_input_focused, ctx);
            }
            ShortcutAction::CloseSearch => {
                self.state.search.close();
            }
            ShortcutAction::SearchMove(delta) => {
                self.state.search.move_selection(delta);
            }
            ShortcutAction::SearchJump { opposite } => {
                if let Some(idx) = self.state.search.selected_index {
                    self.jump_to_search_result(idx, opposite);
                }
            }
            ShortcutAction::NewTab => {
                self.dispatch_app_action(AppAction::NewTab, text_input_focused, ctx);
            }
            ShortcutAction::CloseTab => {
                self.dispatch_app_action(AppAction::CloseTab, text_input_focused, ctx);
            }
            ShortcutAction::NextTab => {
                self.state.pane_mut(side).next_tab();
                self.mark_state_dirty();
            }
            ShortcutAction::PrevTab => {
                self.state.pane_mut(side).prev_tab();
                self.mark_state_dirty();
            }
            ShortcutAction::OpenFilter => {
                self.dispatch_app_action(AppAction::OpenFilter, text_input_focused, ctx);
            }
            ShortcutAction::EditPath => {
                let tab = self.state.active_pane_mut().active_tab_mut();
                tab.path_editing = true;
                tab.focus_path_requested = true;
                tab.path_input = tab.current_path.to_string_lossy().into_owned();
            }
            ShortcutAction::OpenMultiRename => {
                self.dispatch_app_action(AppAction::MultiRename, text_input_focused, ctx);
            }
        }
    }

    fn dispatch_app_action(
        &mut self,
        action: AppAction,
        text_input_focused: bool,
        ctx: &egui::Context,
    ) {
        if !can_execute_action(&self.state, action, text_input_focused) {
            return;
        }
        let side = self.state.active_side;
        match action {
            AppAction::QuickView => {
                let next_open = !self.state.preview.is_open;
                self.state.preview.set_open(next_open);
                if next_open {
                    self.sync_preview_cursor();
                }
            }
            AppAction::OpenExternal => {
                if let Some(entry) = self.state.active_pane().active_tab().cursor_entry()
                    && !entry.is_dir
                    && entry.name != ".."
                {
                    self.worker.send(IoCommand::OpenFile {
                        path: entry.path.clone(),
                    });
                }
            }
            AppAction::CopyOrExtract => {
                self.open_transfer_confirm(side, false);
            }
            AppAction::Move => {
                self.open_transfer_confirm(side, true);
            }
            AppAction::Rename => {
                let tab = self.state.active_pane().active_tab();
                if let Some(entry) = tab.cursor_entry()
                    && entry.name != ".."
                {
                    self.state.modal = Some(ActiveModal::Rename {
                        pane: side,
                        tab_id: tab.id,
                        from: entry.path.clone(),
                        is_dir: entry.is_dir,
                        input: entry.name.clone(),
                        error: None,
                        just_opened: true,
                    });
                }
            }
            AppAction::MultiRename => {
                self.open_multi_rename(side);
            }
            AppAction::CreateDir => {
                let tab = self.state.active_pane().active_tab();
                self.state.modal = Some(ActiveModal::Mkdir {
                    pane: side,
                    tab_id: tab.id,
                    parent_dir: tab.current_path.clone(),
                    input: String::new(),
                    error: None,
                    just_opened: true,
                });
            }
            AppAction::TrashDelete => {
                let tab = self.state.active_pane().active_tab();
                let paths = tab.collect_target_paths();
                if paths.is_empty() {
                    return;
                }
                if self.state.preferences.confirm_trash {
                    self.state.modal = Some(ActiveModal::ConfirmTrash {
                        pane: side,
                        tab_id: tab.id,
                        source_dir: tab.current_path.clone(),
                        paths,
                    });
                } else {
                    let source_dir = tab.current_path.clone();
                    let tab_id = tab.id;
                    let label = format!("Moving {} item(s) to Trash", paths.len());
                    let (task_id, cancel_flag) = self.state.tasks.insert_new(
                        TaskKind::Trash,
                        label,
                        paths.len(),
                        side,
                        tab_id,
                        source_dir.clone(),
                    );
                    self.worker.send(IoCommand::TrashEntries {
                        task_id,
                        pane: side,
                        tab_id,
                        source_dir,
                        paths,
                        cancel_flag,
                    });
                }
            }
            AppAction::RevealInSystemFileManager => {
                let path = self.state.active_pane().active_tab().current_path.clone();
                self.worker.send(IoCommand::OpenFile { path });
            }
            AppAction::Quit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            AppAction::SelectAll => {
                self.state
                    .active_pane_mut()
                    .active_tab_mut()
                    .select_all_visible();
            }
            AppAction::DeselectAll => {
                self.state.active_pane_mut().active_tab_mut().deselect_all();
            }
            AppAction::InvertSelection => {
                self.state
                    .active_pane_mut()
                    .active_tab_mut()
                    .invert_selection();
            }
            AppAction::OpenSearch => {
                if !self.state.search.is_open || self.state.search.root_dir_input.trim().is_empty()
                {
                    let active_dir = self
                        .state
                        .active_pane()
                        .active_tab()
                        .current_path
                        .to_string_lossy()
                        .into_owned();
                    self.state.search.root_dir_input = active_dir;
                }
                self.state.search.is_open = true;
                self.state.search.focus_query_requested = true;
            }
            AppAction::NewTab => self.open_new_tab(side),
            AppAction::CloseTab => {
                let idx = self.state.pane(side).active_tab;
                self.close_tab(side, idx);
            }
            AppAction::SwapPanes => {
                if let Some(((left_id, new_left), (right_id, new_right))) =
                    self.state.swap_pane_paths()
                {
                    self.state.left_pane.active_tab_mut().is_loading = true;
                    self.state.right_pane.active_tab_mut().is_loading = true;
                    self.worker.send(IoCommand::ReadDir {
                        pane: PaneSide::Left,
                        tab_id: left_id,
                        path: new_left,
                    });
                    self.worker.send(IoCommand::ReadDir {
                        pane: PaneSide::Right,
                        tab_id: right_id,
                        path: new_right,
                    });
                    self.mark_state_dirty();
                }
            }
            AppAction::Refresh => self.refresh_pane(side),
            AppAction::GoParent => self.navigate_parent(side),
            AppAction::OpenFilter => {
                let tab = self.state.active_pane_mut().active_tab_mut();
                tab.filter_open = true;
                tab.focus_filter_requested = true;
            }
            AppAction::ToggleHidden => {
                let tab = self.state.pane_mut(side).active_tab_mut();
                tab.toggle_hidden();
                self.state.preferences.show_hidden_default = tab.show_hidden;
                self.mark_state_dirty();
            }
            AppAction::ToggleTheme => {
                let next = match self.state.preferences.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.state.preferences.theme_mode = next;
                apply_theme(ctx, next, self.state.preferences.accent_color);
                self.mark_state_dirty();
            }
            AppAction::SetAccentColor(accent) => {
                self.state.preferences.accent_color = accent;
                apply_theme(ctx, self.state.preferences.theme_mode, accent);
                self.mark_state_dirty();
            }
            AppAction::SetLanguage(lang) => {
                self.state.preferences.language = lang;
                crate::ui::i18n::set_current_language(ctx, lang);
                self.mark_state_dirty();
            }
            AppAction::ToggleSidebar => {
                self.state.preferences.sidebar_open = !self.state.preferences.sidebar_open;
                self.mark_state_dirty();
            }
            AppAction::IncreaseFileListFontSize => {
                self.state.preferences.file_list_font_size =
                    (self.state.preferences.file_list_font_size + 1.0)
                        .clamp(MIN_FILE_LIST_FONT_SIZE, MAX_FILE_LIST_FONT_SIZE);
                self.mark_state_dirty();
            }
            AppAction::DecreaseFileListFontSize => {
                self.state.preferences.file_list_font_size =
                    (self.state.preferences.file_list_font_size - 1.0)
                        .clamp(MIN_FILE_LIST_FONT_SIZE, MAX_FILE_LIST_FONT_SIZE);
                self.mark_state_dirty();
            }
            AppAction::SortBy(col) => {
                self.state
                    .pane_mut(side)
                    .active_tab_mut()
                    .toggle_or_set_sort(col);
                self.mark_state_dirty();
            }
            AppAction::ToggleConfirmTrash => {
                self.state.preferences.confirm_trash = !self.state.preferences.confirm_trash;
                self.mark_state_dirty();
            }
            AppAction::ToggleAutoSilentUpdate => {
                self.state.preferences.auto_silent_update =
                    !self.state.preferences.auto_silent_update;
                self.mark_state_dirty();
            }
            AppAction::OpenPreviewSettings => {
                self.open_preview_settings_modal();
            }
            AppAction::TogglePreviewImage => {
                self.state.preview_settings.image_enabled =
                    !self.state.preview_settings.image_enabled;
                self.mark_state_dirty();
                self.reload_active_preview();
            }
            AppAction::TogglePreviewMarkdown => {
                self.state.preview_settings.markdown_enabled =
                    !self.state.preview_settings.markdown_enabled;
                self.mark_state_dirty();
                self.reload_active_preview();
            }
            AppAction::TogglePreviewAudio => {
                self.state.preview_settings.audio_enabled =
                    !self.state.preview_settings.audio_enabled;
                self.mark_state_dirty();
                self.reload_active_preview();
            }
            AppAction::TogglePreviewVideo => {
                self.state.preview_settings.video_enabled =
                    !self.state.preview_settings.video_enabled;
                self.mark_state_dirty();
                self.reload_active_preview();
            }
            AppAction::SaveWorkspaceNow => {
                if let Some(ref dir) = self.config_dir {
                    let snapshot = snapshot_from_app_state(&self.state);
                    self.worker.send(IoCommand::SaveAppState {
                        config_dir: dir.clone(),
                        snapshot,
                    });
                }
            }
            AppAction::ResetColumnWidths => {
                self.state.column_widths = ColumnWidths::default();
                self.state.column_reset_epoch = self.state.column_reset_epoch.wrapping_add(1);
                self.mark_state_dirty();
            }
            AppAction::CopySelectedPathsToClipboard => {
                let paths = self.state.active_pane().active_tab().collect_target_paths();
                if !paths.is_empty() {
                    let text = paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("\n");
                    ctx.copy_text(text);
                    self.state.status_message =
                        Some(format!("Copied {} path(s) to clipboard.", paths.len()));
                }
            }
            AppAction::HistoryBack => {
                let side = self.state.active_side;
                self.navigate_history_back(side);
            }
            AppAction::HistoryForward => {
                let side = self.state.active_side;
                self.navigate_history_forward(side);
            }
            AppAction::OpenHotlist => {
                let tab = self.state.active_pane().active_tab();
                let current_dir = tab.current_path.clone();
                let mut recent: Vec<PathBuf> = Vec::new();
                for p in tab.history.iter().rev() {
                    if p != &current_dir && !recent.contains(p) {
                        recent.push(p.clone());
                        if recent.len() >= 12 {
                            break;
                        }
                    }
                }
                let entries: Vec<(String, PathBuf)> = self
                    .state
                    .sidebar
                    .sections
                    .quick_access
                    .iter()
                    .chain(self.state.sidebar.sections.locations.iter())
                    .map(|e| (e.label.clone(), e.path.clone()))
                    .collect();
                let favorites: Vec<(String, PathBuf)> = self
                    .state
                    .sidebar
                    .sections
                    .favorites
                    .iter()
                    .map(|e| (e.label.clone(), e.path.clone()))
                    .collect();
                self.state.modal = Some(ActiveModal::Hotlist {
                    current_dir,
                    entries,
                    favorites,
                    recent,
                });
            }
            AppAction::OpenTerminal => {
                let path = self.state.active_pane().active_tab().current_path.clone();
                self.worker.send(IoCommand::OpenTerminal { path });
            }
            AppAction::OpenProperties => {
                if let Some(entry) = self.state.active_pane().active_tab().cursor_entry()
                    && entry.name != ".."
                {
                    let path = entry.path.clone();
                    let request_id = self.state.alloc_properties_request_id();
                    let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    self.state.modal = Some(ActiveModal::Properties {
                        request_id,
                        path: path.clone(),
                        properties: None,
                        cancel_flag: std::sync::Arc::clone(&cancel_flag),
                    });
                    self.worker.send(IoCommand::InspectProperties {
                        request_id,
                        path,
                        cancel_flag,
                    });
                }
            }
            AppAction::CalculateDirSizes => {
                let side = self.state.active_side;
                let tab = self.state.pane(side).active_tab();
                let tab_id = tab.id;
                let targets: Vec<PathBuf> = tab
                    .collect_target_paths()
                    .into_iter()
                    .filter(|p| {
                        tab.entries
                            .iter()
                            .any(|e| &e.path == p && e.is_dir && e.name != "..")
                    })
                    .collect();
                if targets.is_empty() {
                    self.state.status_message = Some("请先选中至少一个文件夹".to_string());
                } else {
                    let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    self.state.status_message =
                        Some(format!("正在后台计算 {} 个文件夹大小...", targets.len()));
                    self.worker.send(IoCommand::CalculateDirSizes {
                        pane: side,
                        tab_id,
                        targets,
                        cancel_flag,
                    });
                }
            }
            AppAction::CreateArchive => {
                let side = self.state.active_side;
                let tab = self.state.pane(side).active_tab();
                if tab.archive_location.is_some() {
                    self.state.status_message = Some("压缩包内不支持再次打包压缩".to_string());
                } else {
                    let sources = tab.collect_target_paths();
                    if !sources.is_empty() {
                        let format = crate::io::archive::ArchiveFormat::Zip;
                        let stem = if sources.len() == 1 {
                            sources[0]
                                .file_stem()
                                .or_else(|| sources[0].file_name())
                                .map(|n| n.to_string_lossy().into_owned())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "archive".to_string())
                        } else {
                            tab.current_path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "archive".to_string())
                        };
                        self.state.modal = Some(ActiveModal::CreateArchive {
                            source_pane: side,
                            source_tab_id: tab.id,
                            target_dir: tab.current_path.clone(),
                            sources,
                            archive_name: format!("{stem}{}", format.extension()),
                            format,
                            error: None,
                            just_opened: true,
                        });
                    }
                }
            }
            AppAction::CreateFile => {
                let side = self.state.active_side;
                let tab = self.state.pane(side).active_tab();
                if tab.archive_location.is_none() {
                    self.state.modal = Some(ActiveModal::NewFile {
                        pane: side,
                        tab_id: tab.id,
                        parent_dir: tab.current_path.clone(),
                        input: String::new(),
                        error: None,
                        just_opened: true,
                    });
                }
            }
            AppAction::PermanentDelete => {
                let side = self.state.active_side;
                let tab = self.state.pane(side).active_tab();
                if tab.archive_location.is_none() {
                    let paths = tab.collect_target_paths();
                    if !paths.is_empty() {
                        self.state.modal = Some(ActiveModal::ConfirmPermanentDelete {
                            pane: side,
                            tab_id: tab.id,
                            source_dir: tab.current_path.clone(),
                            paths,
                        });
                    }
                }
            }
            AppAction::ClipboardCopyFiles | AppAction::ClipboardCutFiles => {
                let is_cut = action == AppAction::ClipboardCutFiles;
                let paths = self.state.active_pane().active_tab().collect_target_paths();
                if !paths.is_empty() {
                    let count = paths.len();
                    let os_res = platform::write_files_to_os_clipboard(&paths);
                    let os_change_count = os_res.as_ref().ok().copied().flatten();
                    self.state.file_clipboard = Some(crate::state::FileClipboardState {
                        paths,
                        is_cut,
                        os_change_count,
                    });
                    let verb = if is_cut { "剪切" } else { "复制" };
                    let suffix = match os_res {
                        Ok(Some(_)) => "（已同步至系统剪贴板）",
                        Ok(None) => "（应用内剪贴板）",
                        Err(_) => "（仅应用内剪贴板）",
                    };
                    self.state.status_message = Some(format!("已{verb} {count} 个项目{suffix}"));
                }
            }
            AppAction::ClipboardPasteFiles => {
                let side = self.state.active_side;
                let tab = self.state.pane(side).active_tab();
                if tab.archive_location.is_some() {
                    self.state.status_message = Some("无法粘贴文件到压缩包内".to_string());
                } else {
                    let target_dir = tab.current_path.clone();
                    let target_tab_id = tab.id;
                    let current_change_count = platform::os_clipboard_change_count();
                    let os_paths = platform::read_files_from_os_clipboard();
                    let (sources, is_move) = resolve_clipboard_paste(
                        self.state.file_clipboard.as_ref(),
                        os_paths,
                        current_change_count,
                    );

                    if sources.is_empty() {
                        self.state.status_message = Some("剪贴板中没有可粘贴的文件".to_string());
                    } else if let Err(msg) = validate_transfer_paths(&sources, &target_dir, false) {
                        self.state.status_message = Some(msg);
                    } else {
                        let source_dir = sources[0]
                            .parent()
                            .map(std::path::Path::to_path_buf)
                            .unwrap_or_else(|| target_dir.clone());
                        let kind = if is_move {
                            TaskKind::Move
                        } else {
                            TaskKind::Copy
                        };
                        let verb = if is_move { "Moving" } else { "Copying" };
                        let label = format!("{verb} {} item(s)", sources.len());
                        let (task_id, cancel_flag) = self.state.tasks.insert_new(
                            kind,
                            label,
                            sources.len(),
                            side,
                            target_tab_id,
                            source_dir.clone(),
                        );
                        let cmd = if is_move {
                            IoCommand::MoveEntries {
                                task_id,
                                source_pane: side,
                                source_tab_id: target_tab_id,
                                source_dir,
                                sources,
                                target_dir,
                                cancel_flag,
                            }
                        } else {
                            IoCommand::CopyEntries {
                                task_id,
                                source_pane: side,
                                source_tab_id: target_tab_id,
                                source_dir,
                                sources,
                                target_dir,
                                cancel_flag,
                            }
                        };
                        self.worker.send(cmd);
                    }
                }
            }
            AppAction::OpenShortcutsHelp => {
                self.state.modal = Some(ActiveModal::ShortcutsHelp);
            }
            AppAction::CheckForUpdates => {
                self.state.modal = Some(ActiveModal::About);
                let already_active_or_ready = matches!(
                    self.state.update_status,
                    UpdateStatus::Checking
                        | UpdateStatus::Downloading { .. }
                        | UpdateStatus::Extracting { .. }
                        | UpdateStatus::ReadyToInstall(_)
                );
                if !already_active_or_ready {
                    self.state.update_status = UpdateStatus::Checking;
                    let mirror = self.state.update_mirror_input.trim().to_string();
                    let mirror_prefix = if mirror.is_empty() {
                        None
                    } else {
                        Some(mirror)
                    };
                    self.worker
                        .send(IoCommand::CheckForUpdates { mirror_prefix });
                }
            }
            AppAction::ApplyReadyUpdate => {
                if let UpdateStatus::ReadyToInstall(prepared) = self.state.update_status.clone() {
                    self.restart_and_install_update(prepared, ctx);
                }
            }
            AppAction::OpenAbout => {
                self.state.modal = Some(ActiveModal::About);
            }
        }
    }

    fn open_multi_rename(&mut self, side: PaneSide) {
        let tab = self.state.pane(side).active_tab();
        if tab.archive_location.is_some() {
            self.state.status_message = Some(
                "Archive is read-only. Extract items to a folder first (F5).".to_string(),
            );
            return;
        }
        let target_paths = tab.collect_target_paths();
        let entry_map: HashMap<&PathBuf, &crate::io::DirEntryInfo> =
            tab.entries.iter().map(|e| (&e.path, e)).collect();

        let targets: Vec<RenameTarget> = target_paths
            .into_iter()
            .filter_map(|p| {
                let entry = entry_map.get(&p)?;
                if entry.name == ".." {
                    return None;
                }
                Some(RenameTarget {
                    source_path: p,
                    old_name: entry.name.clone(),
                    is_dir: entry.is_dir,
                })
            })
            .collect();

        if targets.is_empty() {
            self.state.status_message =
                Some("No eligible entries selected for multi-rename.".to_string());
            return;
        }

        let existing_siblings: HashSet<String> = tab
            .entries
            .iter()
            .filter(|e| e.name != "..")
            .map(|e| e.name.clone())
            .collect();
        let options = RenameOptions::default();
        let plan = build_rename_plan(&targets, &existing_siblings, &options);

        self.state.modal = Some(ActiveModal::MultiRename {
            pane: side,
            tab_id: tab.id,
            parent_dir: tab.current_path.clone(),
            targets,
            existing_siblings,
            options,
            plan,
            just_opened: true,
        });
    }

    fn open_preview_settings_modal(&mut self) {
        let draft = self.state.preview_settings.clone();
        let ffmpeg_status = probe_ffmpeg_status(&draft.ffmpeg_custom_dir);
        self.state.modal = Some(ActiveModal::PreviewSettings {
            draft,
            ffmpeg_status,
        });
    }

    fn reload_active_preview(&mut self) {
        if let Some((request_id, path)) = self.state.preview.force_reload_current() {
            self.worker.send(IoCommand::LoadPreview {
                request_id,
                path,
                settings: self.state.preview_settings.clone(),
            });
        }
    }

    fn sync_quick_app_icons(&mut self) {
        let missing: Vec<PathBuf> = self
            .state
            .sidebar
            .quick_apps
            .iter()
            .filter(|e| !self.state.sidebar.quick_app_icons_requested.contains(&e.path))
            .map(|e| e.path.clone())
            .collect();
        for path in missing {
            self.state
                .sidebar
                .quick_app_icons_requested
                .insert(path.clone());
            self.worker.send(IoCommand::LoadAppIcon { path });
        }
    }

    fn sync_preview_cursor(&mut self) {
        if !self.state.preview.is_open {
            return;
        }
        let tab = self.state.active_pane().active_tab();
        let cursor_path = if tab.archive_location.is_some() {
            None
        } else {
            tab.cursor_entry()
                .filter(|e| e.name != "..")
                .map(|e| e.path.clone())
        };
        self.state.preview.on_cursor_path(cursor_path, Instant::now());
        if let Some((request_id, path)) = self.state.preview.take_ready_request(Instant::now()) {
            self.worker.send(IoCommand::LoadPreview {
                request_id,
                path,
                settings: self.state.preview_settings.clone(),
            });
        }
    }

    fn navigate_preview_image(&mut self, forward: bool) {
        let tab = self.state.active_pane_mut().active_tab_mut();
        if tab.archive_location.is_some() {
            return;
        }
        let len = tab.entries.len();
        if len == 0 {
            return;
        }
        let start = tab.cursor_index.min(len - 1);
        let mut target_path = None;
        for step in 1..=len {
            let idx = if forward {
                (start + step) % len
            } else {
                (start + len - (step % len)) % len
            };
            let entry = &tab.entries[idx];
            if !entry.is_dir && entry.name != ".." && is_supported_image_extension(&entry.path) {
                tab.cursor_index = idx;
                tab.scroll_to_cursor = true;
                target_path = Some(entry.path.clone());
                break;
            }
        }
        if let Some(path) = target_path
            && let Some((request_id, req_path)) = self.state.preview.request_immediate(path)
        {
            self.worker.send(IoCommand::LoadPreview {
                request_id,
                path: req_path,
                settings: self.state.preview_settings.clone(),
            });
        }
    }

    fn open_new_tab(&mut self, side: PaneSide) {
        let tab_id = self.state.alloc_tab_id();
        let path = self.state.pane_mut(side).open_new_tab(tab_id);
        self.worker.send(IoCommand::ReadDir {
            pane: side,
            tab_id,
            path,
        });
        self.mark_state_dirty();
    }

    fn restart_and_install_update(
        &mut self,
        prepared: crate::io::updater::PreparedUpdate,
        ctx: &egui::Context,
    ) {
        if !self.state.install_target.can_install_interactively() {
            self.state.update_status = UpdateStatus::Downloaded(prepared.archive_path);
            self.state.status_message =
                Some("当前运行路径不支持直接自替换，请从“关于”窗口打开安装包。".to_string());
            return;
        }
        match crate::io::updater::apply_staged_update(
            &prepared.staged_payload,
            &self.state.install_target,
            true,
        ) {
            Ok(()) => {
                self.state.pending_silent_install = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(err) => {
                self.state.update_status = UpdateStatus::Error(err.clone());
                self.state.status_message = Some(format!("应用更新失败: {err}"));
            }
        }
    }

    fn close_tab(&mut self, side: PaneSide, index: usize) {
        if self
            .state
            .pane(side)
            .tabs
            .get(index)
            .is_some_and(|t| t.is_locked())
        {
            self.state.status_message = Some("标签页已锁定，请先右键解锁后再关闭。".to_string());
            return;
        }
        let (left_default, right_default) = platform::default_start_dirs();
        let fallback_dir = match side {
            PaneSide::Left => left_default,
            PaneSide::Right => right_default,
        };
        if let Some((tab_id, path)) = self.state.pane_mut(side).close_tab(index, fallback_dir) {
            self.worker.send(IoCommand::ReadDir {
                pane: side,
                tab_id,
                path,
            });
        }
        self.mark_state_dirty();
    }

    fn open_transfer_confirm(&mut self, side: PaneSide, is_move: bool) {
        let src_tab = self.state.pane(side).active_tab();
        let sources = src_tab.collect_target_paths();
        if sources.is_empty() {
            return;
        }
        let opp_tab = self.state.pane(side.opposite()).active_tab();
        if opp_tab.archive_location.is_some() {
            self.state.status_message = Some(
                "Opposite pane is inside a read-only archive. Switch it to a normal directory."
                    .to_string(),
            );
            return;
        }

        if let Some(ref loc) = src_tab.archive_location {
            if is_move {
                self.state.status_message = Some(
                    "Archive is read-only. Use F5 to extract items instead of moving.".to_string(),
                );
                return;
            }
            let selected_inner_paths: Vec<String> = sources
                .iter()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect();
            let dest_dir = opp_tab.current_path.clone();
            let tab_id = src_tab.id;
            let archive_path = loc.archive_path.clone();
            let inner_dir = loc.inner_dir.clone();
            let label = format!("Extracting {} item(s)", selected_inner_paths.len());
            let (task_id, cancel_flag) = self.state.tasks.insert_new(
                TaskKind::Extract,
                label,
                selected_inner_paths.len(),
                side,
                tab_id,
                dest_dir.clone(),
            );
            self.worker.send(IoCommand::ExtractArchive {
                task_id,
                archive_path,
                inner_dir,
                selected_inner_paths,
                dest_dir,
                cancel_flag,
            });
            return;
        }

        let source_tab_id = src_tab.id;
        let source_dir = src_tab.current_path.clone();
        let target_dir = opp_tab.current_path.clone();

        if let Err(msg) = validate_transfer_paths(&sources, &target_dir, is_move) {
            self.state.status_message = Some(msg);
            return;
        }

        self.state.modal = Some(ActiveModal::ConfirmTransfer {
            is_move,
            source_pane: side,
            source_tab_id,
            source_dir,
            target_dir,
            sources,
        });
    }

    fn handle_pane_action(&mut self, action: PaneViewAction, ctx: &egui::Context) {
        match action {
            PaneViewAction::FocusPane(side) => {
                self.state.active_side = side;
            }
            PaneViewAction::SelectRow {
                side,
                row,
                cmd_or_ctrl,
                shift,
            } => {
                self.state
                    .pane_mut(side)
                    .active_tab_mut()
                    .click_select_row(row, cmd_or_ctrl, shift);
            }
            PaneViewAction::OpenRow(side, row) => {
                self.open_row(side, row);
            }
            PaneViewAction::NavigateTo(side, path) => {
                self.navigate_to(side, path);
            }
            PaneViewAction::NavigateToInput(side, raw_input) => {
                let tab_id = self.state.pane(side).active_tab().id;
                self.worker.send(IoCommand::ResolveAndNavigate {
                    pane: side,
                    tab_id,
                    raw_input,
                });
            }
            PaneViewAction::GoParent(side) => {
                self.navigate_parent(side);
            }
            PaneViewAction::HistoryBack(side) => {
                self.navigate_history_back(side);
            }
            PaneViewAction::HistoryForward(side) => {
                self.navigate_history_forward(side);
            }
            PaneViewAction::Refresh(side) => {
                self.refresh_pane(side);
            }
            PaneViewAction::ToggleHidden(side) => {
                let tab = self.state.pane_mut(side).active_tab_mut();
                tab.toggle_hidden();
                self.state.preferences.show_hidden_default = tab.show_hidden;
                self.mark_state_dirty();
            }
            PaneViewAction::ChangeSort(side, col) => {
                self.state
                    .pane_mut(side)
                    .active_tab_mut()
                    .toggle_or_set_sort(col);
                self.mark_state_dirty();
            }
            PaneViewAction::NewTab(side) => {
                self.open_new_tab(side);
            }
            PaneViewAction::CloseTab(side, idx) => {
                self.close_tab(side, idx);
            }
            PaneViewAction::SwitchTab(side, idx) => {
                let pane = self.state.pane_mut(side);
                if idx < pane.tabs.len() {
                    pane.active_tab = idx;
                    self.mark_state_dirty();
                }
            }
            PaneViewAction::SetTabLock(side, idx, mode) => {
                if let Some(tab) = self.state.pane_mut(side).tabs.get_mut(idx) {
                    tab.set_lock_mode(mode);
                    self.mark_state_dirty();
                }
            }
            PaneViewAction::ReturnToLockedDir(side, idx) => {
                let target = {
                    let pane = self.state.pane_mut(side);
                    if idx < pane.tabs.len() {
                        pane.active_tab = idx;
                        pane.tabs[idx].locked_root.clone()
                    } else {
                        None
                    }
                };
                if let Some(path) = target {
                    let tab = self.state.pane_mut(side).active_tab_mut();
                    tab.is_loading = true;
                    tab.error = None;
                    let tab_id = tab.id;
                    self.worker
                        .send(IoCommand::ReadDir { pane: side, tab_id, path });
                    self.mark_state_dirty();
                }
            }
            PaneViewAction::ContextAppAction(side, app_action) => {
                self.state.active_side = side;
                self.dispatch_app_action(app_action, false, ctx);
            }
            PaneViewAction::BeginDragCandidate {
                side,
                tab_id,
                source_dir,
                press_pos,
                items,
            } => {
                self.state.drag_drop = Some(DragDropState {
                    source_pane: side,
                    source_tab_id: tab_id,
                    source_dir,
                    items,
                    press_pos,
                    active: false,
                    started_at: None,
                    hovered_target: None,
                    hovered_favorites: false,
                    hovered_quick_apps: false,
                });
            }
            PaneViewAction::SetDropHover(target) => {
                if let Some(drag) = &mut self.state.drag_drop {
                    drag.hovered_target = Some(target);
                }
            }
            PaneViewAction::ScheduleInlineRename {
                side,
                tab_id,
                from,
                is_dir,
                name,
            } => {
                let trigger_at =
                    std::time::Instant::now() + std::time::Duration::from_millis(380);
                self.state.pending_inline_rename = Some(PendingInlineRename {
                    pane: side,
                    tab_id,
                    from,
                    is_dir,
                    name,
                    trigger_at,
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(380));
            }
            PaneViewAction::CancelInlineRename => {
                self.state.pending_inline_rename = None;
                self.state.inline_rename = None;
            }
            PaneViewAction::RequestThumbnail(path) => {
                if self.thumbnail_requested.insert(path.clone()) {
                    self.worker.send(IoCommand::LoadThumbnail {
                        path,
                        max_dimension: 256,
                        custom_ffmpeg_dir: self.state.preview_settings.ffmpeg_custom_dir.clone(),
                    });
                }
            }
            PaneViewAction::CommitInlineRename => {
                if let Some(rename) = self.state.inline_rename.take() {
                    let old_name = rename
                        .from
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if rename.input.trim() != old_name {
                        match validate_entry_name(&rename.input) {
                            Ok(valid) => {
                                self.worker.send(IoCommand::RenameEntry {
                                    pane: rename.pane,
                                    tab_id: rename.tab_id,
                                    from: rename.from,
                                    new_name: valid.to_string(),
                                });
                            }
                            Err(msg) => {
                                self.state.status_message = Some(msg);
                            }
                        }
                    }
                }
            }
        }
    }

    fn navigate_history_back(&mut self, side: PaneSide) {
        let locked = self.state.pane(side).active_tab().lock_mode == TabLockMode::Locked;
        let target = if locked {
            self.state.pane(side).active_tab().history.last().cloned()
        } else {
            self.state.pane_mut(side).active_tab_mut().pop_history_back()
        };
        if let Some(target) = target {
            self.navigate_to(side, target);
        }
    }

    fn navigate_history_forward(&mut self, side: PaneSide) {
        let locked = self.state.pane(side).active_tab().lock_mode == TabLockMode::Locked;
        let target = if locked {
            self.state
                .pane(side)
                .active_tab()
                .forward_history
                .last()
                .cloned()
        } else {
            self.state
                .pane_mut(side)
                .active_tab_mut()
                .pop_history_forward()
        };
        if let Some(target) = target {
            self.navigate_to(side, target);
        }
    }

    fn navigate_to(&mut self, side: PaneSide, path: PathBuf) {
        if self.state.pane(side).active_tab().lock_mode == TabLockMode::Locked {
            let tab_id = self.state.alloc_tab_id();
            let mut new_tab = TabState::new(tab_id, path.clone());
            new_tab.show_hidden = self.state.preferences.show_hidden_default;
            let pane = self.state.pane_mut(side);
            pane.tabs.push(new_tab);
            pane.active_tab = pane.tabs.len() - 1;
            self.worker.send(IoCommand::ReadDir { pane: side, tab_id, path });
            self.mark_state_dirty();
            return;
        }
        let tab = self.state.pane_mut(side).active_tab_mut();
        tab.is_loading = true;
        tab.error = None;
        let tab_id = tab.id;
        self.worker.send(IoCommand::ReadDir { pane: side, tab_id, path });
        self.mark_state_dirty();
    }

    fn navigate_parent(&mut self, side: PaneSide) {
        let tab = self.state.pane_mut(side).active_tab_mut();
        if let Some(loc) = tab.archive_location.clone() {
            if loc.inner_dir.is_empty() {
                let host_parent = loc
                    .archive_path
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| tab.current_path.clone());
                tab.pending_focus_path = Some(loc.archive_path);
                self.navigate_to(side, host_parent);
            } else {
                let parent_inner = loc
                    .inner_dir
                    .rsplit_once('/')
                    .map(|(p, _)| p.to_string())
                    .unwrap_or_default();
                let tab_id = tab.id;
                tab.is_loading = true;
                self.worker.send(IoCommand::ReadArchiveDir {
                    pane: side,
                    tab_id,
                    archive_path: loc.archive_path,
                    inner_dir: parent_inner,
                });
            }
            return;
        }

        let current = tab.current_path.clone();
        if let Some(parent) = current.parent() {
            self.navigate_to(side, parent.to_path_buf());
        }
    }

    fn refresh_pane(&mut self, side: PaneSide) {
        let tab = self.state.pane_mut(side).active_tab_mut();
        tab.is_loading = true;
        let tab_id = tab.id;
        if let Some(ref loc) = tab.archive_location {
            self.worker.send(IoCommand::ReadArchiveDir {
                pane: side,
                tab_id,
                archive_path: loc.archive_path.clone(),
                inner_dir: loc.inner_dir.clone(),
            });
        } else {
            let path = tab.current_path.clone();
            self.worker.send(IoCommand::ReadDir { pane: side, tab_id, path });
        }
    }

    fn open_row(&mut self, side: PaneSide, row: usize) {
        let tab = self.state.pane(side).active_tab();
        let in_archive = tab.archive_location.clone();
        let entry = tab.visible_entry(row).cloned();
        let tab_id = tab.id;
        let Some(entry) = entry else {
            return;
        };

        if let Some(loc) = in_archive {
            if entry.is_dir {
                let next_inner = entry.path.to_string_lossy().replace('\\', "/");
                self.state.pane_mut(side).active_tab_mut().is_loading = true;
                self.worker.send(IoCommand::ReadArchiveDir {
                    pane: side,
                    tab_id,
                    archive_path: loc.archive_path,
                    inner_dir: next_inner,
                });
            } else {
                self.state.status_message = Some(
                    "Archive is read-only. Press F5 to extract this file to the opposite pane."
                        .to_string(),
                );
            }
            return;
        }

        if entry.is_dir {
            self.navigate_to(side, entry.path);
        } else if is_supported_archive(&entry.path) {
            self.state.pane_mut(side).active_tab_mut().is_loading = true;
            self.worker.send(IoCommand::ReadArchiveDir {
                pane: side,
                tab_id,
                archive_path: entry.path,
                inner_dir: String::new(),
            });
        } else {
            self.worker.send(IoCommand::OpenFile { path: entry.path });
        }
    }

    fn start_search(&mut self) {
        let active_dir = self.state.active_pane().active_tab().current_path.clone();
        let root_dir = parse_search_root(&self.state.search.root_dir_input, &active_dir);
        let query = self.state.search.query.clone();
        if query.trim().is_empty() {
            return;
        }
        let case_sensitive = self.state.search.case_sensitive;
        let include_hidden = self.state.search.include_hidden;
        let max_results = self.state.search.max_results;
        let (search_id, cancel_flag) = self.state.search.begin_search();
        self.worker.send(IoCommand::StartSearch {
            search_id,
            root_dir,
            query,
            case_sensitive,
            include_hidden,
            max_results,
            cancel_flag,
        });
    }

    fn jump_to_search_result(&mut self, index: usize, opposite: bool) {
        let Some(item) = self.state.search.results.get(index).cloned() else {
            return;
        };
        let (target_dir, focus_path) = compute_jump_target(&item);
        let target_side = if opposite {
            self.state.active_side.opposite()
        } else {
            self.state.active_side
        };

        self.state.active_side = target_side;
        self.state.search.results_focused = false;
        let tab = self.state.pane_mut(target_side).active_tab_mut();
        tab.pending_focus_path = focus_path;
        self.navigate_to(target_side, target_dir);
    }

    fn handle_search_panel_action(&mut self, action: SearchPanelAction) {
        match action {
            SearchPanelAction::StartSearch => self.start_search(),
            SearchPanelAction::StopSearch => self.state.search.cancel_active(),
            SearchPanelAction::ClearResults => self.state.search.clear_results(),
            SearchPanelAction::ClosePanel => self.state.search.close(),
            SearchPanelAction::UseActivePaneRoot => {
                self.state.search.root_dir_input = self
                    .state
                    .active_pane()
                    .active_tab()
                    .current_path
                    .to_string_lossy()
                    .into_owned();
            }
            SearchPanelAction::UseOppositePaneRoot => {
                let opp = self.state.active_side.opposite();
                self.state.search.root_dir_input = self
                    .state
                    .pane(opp)
                    .active_tab()
                    .current_path
                    .to_string_lossy()
                    .into_owned();
            }
            SearchPanelAction::FocusResults => {
                self.state.search.results_focused = true;
                if self.state.search.selected_index.is_none()
                    && !self.state.search.results.is_empty()
                {
                    self.state.search.selected_index = Some(0);
                    self.state.search.scroll_to_selected = true;
                }
            }
            SearchPanelAction::SelectRow(idx) => {
                self.state.search.selected_index = Some(idx);
                self.state.search.results_focused = true;
            }
            SearchPanelAction::JumpToResult { index, opposite } => {
                self.jump_to_search_result(index, opposite);
            }
        }
    }
}

impl eframe::App for FileManagerApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !cfg!(test) {
            crate::ui::macos_menu::install_once(ctx);
            if crate::ui::macos_menu::take_open_about() {
                self.state.modal = Some(ActiveModal::About);
            }
            if crate::ui::macos_menu::take_check_updates() {
                self.dispatch_app_action(AppAction::CheckForUpdates, false, ctx);
            }
        }
        if !self.state.silent_update_started {
            self.state.silent_update_started = true;
            crate::io::updater::cleanup_stale_update_artifacts();
            if self.state.preferences.auto_silent_update && !cfg!(test) {
                let mirror = self.state.update_mirror_input.trim().to_string();
                let mirror_prefix = if mirror.is_empty() {
                    None
                } else {
                    Some(mirror)
                };
                self.worker.send(IoCommand::CheckAndStageSilentUpdate {
                    mirror_prefix,
                    cancel_flag: Arc::new(AtomicBool::new(false)),
                });
            }
        }
        let size = ctx.content_rect().size();
        self.state.sync_window_size(size.x, size.y);
        self.drain_worker_events(ctx);
        if let Some(prepared) = self.state.pending_immediate_restart.take() {
            self.restart_and_install_update(prepared, ctx);
        }
        self.sync_watched_dirs();
        self.sync_quick_app_icons();
        self.sync_preview_cursor();
        self.flush_debounced_save();
    }

    fn on_exit(&mut self) {
        if let Some(ref dir) = self.config_dir
            && self.debouncer.is_dirty()
        {
            let snapshot = snapshot_from_app_state(&self.state);
            let _ = save_state_to_dir(dir, &snapshot);
        }
        if let Some(prepared) = self.state.pending_silent_install.take()
            && self.state.install_target.can_install_silently_on_exit()
        {
            let _ = crate::io::updater::apply_staged_update(
                &prepared.staged_payload,
                &self.state.install_target,
                false,
            );
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if platform::take_native_drag_moved_flag() {
            for side in [PaneSide::Left, PaneSide::Right] {
                let tab = self.state.pane_mut(side).active_tab_mut();
                if tab.archive_location.is_none() {
                    tab.is_loading = true;
                    let tab_id = tab.id;
                    let path = tab.current_path.clone();
                    self.worker.send(IoCommand::ReadDir {
                        pane: side,
                        tab_id,
                        path,
                    });
                }
            }
        }
        let modal_open = self.state.modal.is_some()
            || (self.state.preview.is_open && self.state.preview.image_lightbox);
        let text_input_focused = ui.ctx().egui_wants_keyboard_input();
        let shortcuts = collect_shortcuts(
            ui.ctx(),
            modal_open,
            self.state.search.is_open,
            self.state.search.results_focused,
        );
        let ctx = ui.ctx().clone();
        for action in shortcuts {
            self.handle_shortcut(action, text_input_focused, &ctx);
        }

        if let Some(menu_action) = render_main_menu_bar(ui, &self.state, text_input_focused) {
            self.dispatch_app_action(menu_action, text_input_focused, &ctx);
        }
        if let Some(toolbar_action) = render_icon_toolbar(ui, &self.state, text_input_focused) {
            self.dispatch_app_action(toolbar_action, text_input_focused, &ctx);
        }
        if let Some(clicked_action) = render_function_key_bar(ui, &self.state, text_input_focused) {
            self.dispatch_app_action(clicked_action, text_input_focused, &ctx);
        }

        if self.state.search.is_open {
            let active_dir = self.state.active_pane().active_tab().current_path.clone();
            let opposite_dir = self
                .state
                .pane(self.state.active_side.opposite())
                .active_tab()
                .current_path
                .clone();
            let search_actions =
                render_search_panel(ui, &mut self.state.search, &active_dir, &opposite_dir);
            for action in search_actions {
                self.handle_search_panel_action(action);
            }
        }

        if self.state.preview.is_open {
            match render_preview_panel(ui, &mut self.state.preview, &self.state.preview_settings) {
                PreviewPanelAction::None => {}
                PreviewPanelAction::Close => self.state.preview.set_open(false),
                PreviewPanelAction::ToggleDetached => {
                    self.state.preview.detached = !self.state.preview.detached;
                }
                PreviewPanelAction::PrevImage => self.navigate_preview_image(false),
                PreviewPanelAction::NextImage => self.navigate_preview_image(true),
                PreviewPanelAction::SetPdfPage(page) => {
                    if let Some((request_id, path, target_page)) =
                        self.state.preview.request_pdf_page(page)
                    {
                        self.worker.send(IoCommand::LoadPdfPage {
                            request_id,
                            path,
                            page: target_page,
                            max_dimension: self
                                .state
                                .preview_settings
                                .pdf_max_dimension
                                .clamp(512, 2_048),
                        });
                    }
                }
                PreviewPanelAction::NavigateArchiveDir(inner_dir) => {
                    if let Some((request_id, archive_path, dir)) =
                        self.state.preview.request_archive_dir(inner_dir)
                    {
                        self.worker.send(IoCommand::LoadArchivePreviewDir {
                            request_id,
                            archive_path,
                            inner_dir: dir,
                        });
                    }
                }
                PreviewPanelAction::ExtractArchiveEntry {
                    archive_path,
                    inner_dir,
                    selected_inner_paths,
                } => {
                    let opp_side = self.state.active_side.opposite();
                    let opp_tab = self.state.pane(opp_side).active_tab();
                    if opp_tab.archive_location.is_some() {
                        self.state.status_message =
                            Some("对侧面板当前位于压缩包内，请先切换到普通目录再解压。".to_string());
                    } else {
                        let dest_dir = opp_tab.current_path.clone();
                        let src_side = self.state.active_side;
                        let src_tab_id = self.state.pane(src_side).active_tab().id;
                        let count = selected_inner_paths.len().max(1);
                        let label = if selected_inner_paths.is_empty() {
                            format!(
                                "Extracting {}",
                                archive_path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "archive".to_string())
                            )
                        } else {
                            format!("Extracting {} item(s)", selected_inner_paths.len())
                        };
                        let (task_id, cancel_flag) = self.state.tasks.insert_new(
                            TaskKind::Extract,
                            label,
                            count,
                            src_side,
                            src_tab_id,
                            dest_dir.clone(),
                        );
                        self.worker.send(IoCommand::ExtractArchive {
                            task_id,
                            archive_path,
                            inner_dir,
                            selected_inner_paths,
                            dest_dir,
                            cancel_flag,
                        });
                    }
                }
                PreviewPanelAction::PlayVideoFrom { start_ms } => {
                    if let Some((params, cancel_flag, frame_slot)) = self
                        .state
                        .preview
                        .start_video_session_with_settings(start_ms, &self.state.preview_settings)
                    {
                        self.worker.send(IoCommand::StartVideoPlayback {
                            params,
                            cancel_flag,
                            frame_slot,
                        });
                    }
                }
                PreviewPanelAction::PauseVideo => {
                    self.state.preview.pause_video_session();
                }
                PreviewPanelAction::OpenCurrentExternally => {
                    if let Some(path) = self.state.preview.current_path.clone() {
                        self.worker.send(IoCommand::OpenFile { path });
                    }
                }
                PreviewPanelAction::OpenSettings => {
                    self.open_preview_settings_modal();
                }
            }
        }

        let (pointer_down, pointer_pos, esc_pressed) = ctx.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if let Some(drag) = self.state.preview.archive_drag.clone() {
            if esc_pressed {
                self.state.preview.archive_drag = None;
            } else if pointer_down {
                if let Some(pos) = pointer_pos {
                    let painter = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::unique("luna_archive_preview_drag_overlay"),
                    ));
                    let pal = crate::ui::theme::palette_with_accent(
                        self.state.preferences.theme_mode,
                        self.state.preferences.accent_color,
                    );
                    let label = format!("释放以解压: {}", drag.display_name);
                    let galley = painter.layout_no_wrap(
                        label,
                        egui::FontId::proportional(12.0),
                        pal.accent_on_primary,
                    );
                    let badge_size = galley.size() + egui::vec2(18.0, 8.0);
                    let badge_rect =
                        egui::Rect::from_min_size(pos + egui::vec2(14.0, 14.0), badge_size);
                    painter.rect_filled(
                        badge_rect,
                        egui::CornerRadius::same(6),
                        pal.accent_primary,
                    );
                    painter.galley(
                        badge_rect.center() - galley.size() * 0.5,
                        galley,
                        pal.accent_on_primary,
                    );
                }
            } else {
                self.state.preview.archive_drag = None;
                let last_pane_rects = ctx
                    .data(|d| {
                        d.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique(
                            "luna_last_pane_rects",
                        ))
                    })
                    .unwrap_or((egui::Rect::NOTHING, egui::Rect::NOTHING));
                let target_side = pointer_pos.and_then(|pos| {
                    if last_pane_rects.0.contains(pos) {
                        Some(PaneSide::Left)
                    } else if last_pane_rects.1.contains(pos) {
                        Some(PaneSide::Right)
                    } else {
                        None
                    }
                });
                if let Some(side) = target_side {
                    let dest_tab = self.state.pane(side).active_tab();
                    if dest_tab.archive_location.is_none() {
                        let dest_dir = dest_tab.current_path.clone();
                        let src_side = self.state.active_side;
                        let src_tab_id = self.state.pane(src_side).active_tab().id;
                        let (task_id, cancel_flag) = self.state.tasks.insert_new(
                            TaskKind::Extract,
                            format!("Extracting {}", drag.display_name),
                            1,
                            src_side,
                            src_tab_id,
                            dest_dir.clone(),
                        );
                        self.worker.send(IoCommand::ExtractArchive {
                            task_id,
                            archive_path: drag.archive_path,
                            inner_dir: drag.inner_dir,
                            selected_inner_paths: vec![drag.inner_path],
                            dest_dir,
                            cancel_flag,
                        });
                    }
                }
            }
        }
        if modal_open || esc_pressed {
            self.state.drag_drop = None;
        } else if let Some(drag) = &mut self.state.drag_drop {
            if !drag.active
                && pointer_down
                && let Some(pos) = pointer_pos
            {
                let dx = pos.x - drag.press_pos[0];
                let dy = pos.y - drag.press_pos[1];
                if dx.hypot(dy) >= 6.0 {
                    drag.active = true;
                    drag.started_at = Some(std::time::Instant::now());
                }
            }
            if drag.active {
                drag.hovered_target = None;
                drag.hovered_favorites = false;
                drag.hovered_quick_apps = false;
            }
        }

        let sidebar_actions = render_sidebar(ui, &mut self.state);
        for action in sidebar_actions {
            match action {
                SidebarAction::Navigate { path, opposite } => {
                    let target_side = if opposite {
                        self.state.active_side.opposite()
                    } else {
                        self.state.active_side
                    };
                    self.state.active_side = target_side;
                    self.navigate_to(target_side, path);
                }
                SidebarAction::ToggleSidebar => {
                    self.dispatch_app_action(AppAction::ToggleSidebar, text_input_focused, &ctx);
                }
                SidebarAction::HoverFavoritesDrop => {
                    if let Some(drag) = &mut self.state.drag_drop {
                        drag.hovered_favorites = true;
                    }
                }
                SidebarAction::RemoveFavorite(path) => {
                    if self.state.sidebar.remove_favorite(&path) {
                        self.mark_state_dirty();
                        self.state.status_message = Some("已从个人收藏移除".to_string());
                    }
                }
                SidebarAction::HoverQuickAppsDrop => {
                    if let Some(drag) = &mut self.state.drag_drop {
                        drag.hovered_quick_apps = true;
                    }
                }
                SidebarAction::LaunchQuickApp(path) => {
                    self.worker.send(IoCommand::OpenFile { path });
                }
                SidebarAction::RemoveQuickApp(path) => {
                    if self.state.sidebar.remove_quick_app(&path) {
                        self.mark_state_dirty();
                        self.state.status_message = Some("已从应用直达移除".to_string());
                    }
                }
                SidebarAction::RefreshNetworkInfo => {
                    self.worker.send(IoCommand::ReadNetworkInfo);
                }
            }
        }

        egui::CentralPanel::default().show(ui, |ui| {
            let mut pending_actions = Vec::new();
            let active_side = self.state.active_side;

            // Reserve bottom status bar & task bar before laying out the dual panes so
            // they are never pushed underneath `function_key_bar`.
            let mut restart_prepared = None;
            let central_bg = ui.visuals().panel_fill;
            let has_status_notice = self.state.status_message.is_some()
                || matches!(self.state.update_status, UpdateStatus::ReadyToInstall(_));
            if has_status_notice {
                egui::Panel::bottom("luna_central_status_bar")
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(central_bg)
                            .inner_margin(egui::Margin {
                                left: 0,
                                right: 0,
                                top: 6,
                                bottom: 0,
                            }),
                    )
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 20.0;
                            if let Some(msg) = self.state.status_message.clone() {
                                ui.colored_label(egui::Color32::from_rgb(220, 100, 100), msg);
                                if ui.small_button("Dismiss").clicked() {
                                    self.state.status_message = None;
                                }
                            }
                            if let UpdateStatus::ReadyToInstall(ref prepared) =
                                self.state.update_status
                            {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button("立即重启更新")
                                            .on_hover_text(format!(
                                                "新版本 v{} 已静默下载就绪，点击重启并应用更新",
                                                prepared.version
                                            ))
                                            .clicked()
                                        {
                                            restart_prepared = Some(prepared.clone());
                                        }
                                        ui.colored_label(
                                            egui::Color32::from_rgb(46, 160, 67),
                                            format!("新版本 v{} 已就绪", prepared.version),
                                        );
                                    },
                                );
                            }
                        });
                    });
            }

            if !self.state.tasks.is_empty() {
                egui::Panel::bottom("luna_central_task_bar")
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(central_bg)
                            .inner_margin(egui::Margin {
                                left: 0,
                                right: 0,
                                top: 4,
                                bottom: 0,
                            }),
                    )
                    .show(ui, |ui| {
                        for task in self.state.tasks.iter() {
                            ui.horizontal(|ui| {
                                let progress = if task.bytes_total > 0 {
                                    (task.bytes_done as f32) / (task.bytes_total as f32)
                                } else if task.total > 0 {
                                    (task.completed as f32) / (task.total as f32)
                                } else {
                                    0.0
                                };
                                let item_label = task.current_item.as_deref().unwrap_or("");
                                let bytes_text = if task.bytes_total > 0 {
                                    format!(
                                        " [{}/{}]",
                                        format_bytes(task.bytes_done),
                                        format_bytes(task.bytes_total)
                                    )
                                } else {
                                    String::new()
                                };
                                ui.label(format!(
                                    "{} ({}/{}){} {}",
                                    task.label, task.completed, task.total, bytes_text, item_label
                                ));
                                ui.add(
                                    egui::ProgressBar::new(progress)
                                        .desired_width(160.0)
                                        .show_percentage(),
                                );
                                if task.is_cancelling() {
                                    ui.label("Cancelling...");
                                } else if ui.small_button("Cancel").clicked() {
                                    task.cancel();
                                }
                            });
                        }
                    });
            }

            let available_height = ui.available_height();

            let mut left_pane_rect = egui::Rect::NOTHING;
            let mut right_pane_rect = egui::Rect::NOTHING;
            ui.allocate_ui_with_layout(
                egui::Vec2::new(ui.available_width(), available_height.max(100.0)),
                egui::Layout::left_to_right(egui::Align::Min),
                |ui| {
                    let pane_width = ((ui.available_width() - 6.0) * 0.5).max(120.0);
                    let pane_height = ui.available_height();

                    let column_widths = self.state.column_widths;
                    let column_reset_epoch = self.state.column_reset_epoch;
                    let theme_mode = self.state.preferences.theme_mode;
                    let accent_color = self.state.preferences.accent_color;
                    let file_list_font_size = self.state.preferences.file_list_font_size;
                    let left_in_archive =
                        self.state.left_pane.active_tab().archive_location.is_some();
                    let right_in_archive = self
                        .state
                        .right_pane
                        .active_tab()
                        .archive_location
                        .is_some();

                    if let Some(pending) = &self.state.pending_inline_rename {
                        if modal_open
                            || active_side != pending.pane
                            || self.state.pane(pending.pane).active_tab().id != pending.tab_id
                        {
                            self.state.pending_inline_rename = None;
                        } else {
                            let now = std::time::Instant::now();
                            if now >= pending.trigger_at {
                                if let Some(p) = self.state.pending_inline_rename.take() {
                                    self.state.inline_rename = Some(InlineRenameState {
                                        pane: p.pane,
                                        tab_id: p.tab_id,
                                        from: p.from,
                                        is_dir: p.is_dir,
                                        input: p.name,
                                        just_opened: true,
                                    });
                                }
                            } else {
                                ctx.request_repaint_after(pending.trigger_at - now);
                            }
                        }
                    }

                    let left_resp = ui.allocate_ui_with_layout(
                        egui::Vec2::new(pane_width, pane_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            pending_actions.extend(render_pane(
                                ui,
                                PaneSide::Left,
                                &mut self.state.left_pane,
                                &mut self.state.inline_rename,
                                &PaneRenderConfig {
                                    is_active: active_side == PaneSide::Left,
                                    opp_in_archive: right_in_archive,
                                    modal_open,
                                    column_widths: &column_widths,
                                    column_reset_epoch,
                                    theme_mode,
                                    accent_color,
                                    file_list_font_size,
                                    drag_drop: self.state.drag_drop.as_ref(),
                                    thumbnails: Some(&self.thumbnail_textures),
                                },
                            ));
                        },
                    );
                    left_pane_rect = left_resp.response.rect;

                    ui.add_space(6.0);

                    let right_resp = ui.allocate_ui_with_layout(
                        egui::Vec2::new(pane_width, pane_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            pending_actions.extend(render_pane(
                                ui,
                                PaneSide::Right,
                                &mut self.state.right_pane,
                                &mut self.state.inline_rename,
                                &PaneRenderConfig {
                                    is_active: active_side == PaneSide::Right,
                                    opp_in_archive: left_in_archive,
                                    modal_open,
                                    column_widths: &column_widths,
                                    column_reset_epoch,
                                    theme_mode,
                                    accent_color,
                                    file_list_font_size,
                                    drag_drop: self.state.drag_drop.as_ref(),
                                    thumbnails: Some(&self.thumbnail_textures),
                                },
                            ));
                        },
                    );
                    right_pane_rect = right_resp.response.rect;
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            egui::Id::unique("luna_last_pane_rects"),
                            (left_pane_rect, right_pane_rect),
                        );
                    });
                },
            );

            if let Some(prepared) = restart_prepared {
                self.restart_and_install_update(prepared, &ctx);
            }

            for action in pending_actions {
                self.handle_pane_action(action, &ctx);
            }

            let (hovered_ext_count, dropped_files, hover_pos, latest_pos, viewport_rect, pointer_down) =
                ctx.input(|i| {
                    (
                        i.raw.hovered_files.len(),
                        i.raw.dropped_files.clone(),
                        i.pointer.hover_pos(),
                        i.pointer.latest_pos(),
                        i.viewport_rect(),
                        i.pointer.primary_down(),
                    )
                });
            let ext_pointer = hover_pos.or(latest_pos);
            let ext_target_pane = ext_pointer.and_then(|pos| {
                if left_pane_rect.contains(pos) {
                    Some((PaneSide::Left, left_pane_rect))
                } else if right_pane_rect.contains(pos) {
                    Some((PaneSide::Right, right_pane_rect))
                } else {
                    None
                }
            });

            if !modal_open
                && hovered_ext_count > 0
                && let Some((side, target_rect)) = ext_target_pane
                && self.state.pane(side).active_tab().archive_location.is_none()
            {
                let pal = crate::ui::theme::palette_with_accent(
                    self.state.preferences.theme_mode,
                    self.state.preferences.accent_color,
                );
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::unique("luna_external_drop_highlight"),
                ));
                painter.rect_filled(
                    target_rect,
                    egui::CornerRadius::same(6),
                    pal.accent_primary.gamma_multiply(0.08),
                );
                painter.rect_stroke(
                    target_rect,
                    egui::CornerRadius::same(6),
                    egui::Stroke::new(2.0, pal.accent_primary),
                    egui::StrokeKind::Inside,
                );
                let hint = format!("释放 {hovered_ext_count} 个项目以复制或移动到当前目录");
                let hint_galley = painter.layout_no_wrap(
                    hint,
                    egui::FontId::proportional(12.0),
                    pal.accent_on_primary,
                );
                let badge_size = hint_galley.size() + egui::vec2(20.0, 10.0);
                let badge_rect = egui::Rect::from_center_size(
                    egui::pos2(target_rect.center().x, target_rect.bottom() - 26.0),
                    badge_size,
                );
                painter.rect_filled(
                    badge_rect,
                    egui::CornerRadius::same(12),
                    pal.accent_primary,
                );
                painter.galley(
                    badge_rect.center() - hint_galley.size() * 0.5,
                    hint_galley,
                    pal.accent_on_primary,
                );
            }

            if !modal_open && !dropped_files.is_empty() {
                let sources = collect_dropped_paths(&dropped_files);
                if !sources.is_empty() {
                    let target_side = ext_target_pane
                        .map(|(side, _)| side)
                        .unwrap_or(self.state.active_side);
                    let tab = self.state.pane(target_side).active_tab();
                    if tab.archive_location.is_some() {
                        self.state.status_message =
                            Some("无法向压缩包内直接拖入外部文件".to_string());
                    } else {
                        let target_dir = tab.current_path.clone();
                        let target_tab_id = tab.id;
                        if let Err(msg) = validate_transfer_paths(&sources, &target_dir, false) {
                            self.state.status_message = Some(msg);
                        } else {
                            let source_dir = sources[0]
                                .parent()
                                .map(std::path::Path::to_path_buf)
                                .unwrap_or_else(|| target_dir.clone());
                            self.state.active_side = target_side;
                            self.state.modal = Some(ActiveModal::ConfirmDropTransfer {
                                source_pane: target_side,
                                source_tab_id: target_tab_id,
                                source_dir,
                                target_dir,
                                sources,
                            });
                        }
                    }
                }
            }

            if !pointer_down {
                if let Some(drag) = self.state.drag_drop.take()
                    && drag.active
                {
                    if drag.hovered_quick_apps {
                        let mut added = 0usize;
                        for item in drag.items.into_iter().filter(is_app_launch_candidate) {
                            if self.state.sidebar.add_quick_app(item.name, item.path) {
                                added += 1;
                            }
                        }
                        if added > 0 {
                            self.mark_state_dirty();
                            self.state.status_message = Some(format!("已添加 {added} 个应用到应用直达"));
                        } else {
                            self.state.status_message = Some("该应用已在应用直达中".to_string());
                        }
                    } else if drag.hovered_favorites {
                        let mut added = 0usize;
                        for item in drag.items.into_iter().filter(|i| i.is_dir) {
                            if self.state.sidebar.add_favorite(item.name, item.path) {
                                added += 1;
                            }
                        }
                        if added > 0 {
                            self.mark_state_dirty();
                            self.state.status_message = Some(format!("已添加 {added} 个文件夹到个人收藏"));
                        } else {
                            self.state.status_message = Some("该文件夹已在个人收藏中".to_string());
                        }
                    } else if let Some(target) = drag.hovered_target {
                        let sources: Vec<std::path::PathBuf> =
                            drag.items.into_iter().map(|i| i.path).collect();
                        if let Err(msg) = validate_transfer_paths(&sources, &target.dir, false) {
                            self.state.status_message = Some(msg);
                        } else {
                            self.state.modal = Some(ActiveModal::ConfirmDropTransfer {
                                source_pane: drag.source_pane,
                                source_tab_id: drag.source_tab_id,
                                source_dir: drag.source_dir,
                                target_dir: target.dir,
                                sources,
                            });
                        }
                    }
                }
            } else if let Some(drag) = &self.state.drag_drop
                && drag.active
            {
                let leaving = is_pointer_leaving_window(
                    [
                        viewport_rect.min.x,
                        viewport_rect.min.y,
                        viewport_rect.max.x,
                        viewport_rect.max.y,
                    ],
                    hover_pos.map(|p| [p.x, p.y]),
                    latest_pos.map(|p| [p.x, p.y]),
                );
                let can_drag_out = self
                    .state
                    .pane(drag.source_pane)
                    .active_tab()
                    .archive_location
                    .is_none();
                if leaving && can_drag_out {
                    let paths: Vec<PathBuf> = drag.items.iter().map(|i| i.path.clone()).collect();
                    use raw_window_handle::HasWindowHandle as _;
                    if let Ok(handle) = frame.window_handle() {
                        match platform::start_native_file_drag(&ctx, handle.as_raw(), &paths) {
                            NativeDragOutcome::Started => {
                                self.state.drag_drop = None;
                            }
                            NativeDragOutcome::Unsupported => {
                                self.state.status_message =
                                    Some("当前平台暂不支持将文件拖出到系统窗口外".to_string());
                                render_drag_overlay(
                                    &ctx,
                                    drag,
                                    self.state.preferences.theme_mode,
                                    self.state.preferences.accent_color,
                                );
                            }
                            NativeDragOutcome::Failed(err) => {
                                self.state.status_message =
                                    Some(format!("启动系统拖出失败: {err}"));
                                render_drag_overlay(
                                    &ctx,
                                    drag,
                                    self.state.preferences.theme_mode,
                                    self.state.preferences.accent_color,
                                );
                            }
                        }
                    } else {
                        render_drag_overlay(
                            &ctx,
                            drag,
                            self.state.preferences.theme_mode,
                            self.state.preferences.accent_color,
                        );
                    }
                } else {
                    render_drag_overlay(
                        &ctx,
                        drag,
                        self.state.preferences.theme_mode,
                        self.state.preferences.accent_color,
                    );
                }
            }
        });

        if let Some(mut modal) = self.state.modal.take() {
            match render_modal(
                ui.ctx(),
                &mut modal,
                &self.state.update_status,
                &self.state.install_target,
                &mut self.state.update_mirror_input,
            ) {
                DialogAction::None => {
                    self.state.modal = Some(modal);
                }
                DialogAction::Cancel => {}
                DialogAction::SubmitMkdir {
                    pane,
                    tab_id,
                    parent_dir,
                    name,
                } => {
                    self.worker.send(IoCommand::CreateDir {
                        pane,
                        tab_id,
                        parent_dir,
                        name,
                    });
                }
                DialogAction::SubmitRename {
                    pane,
                    tab_id,
                    from,
                    new_name,
                } => {
                    self.worker.send(IoCommand::RenameEntry {
                        pane,
                        tab_id,
                        from,
                        new_name,
                    });
                }
                DialogAction::SubmitTrash {
                    pane,
                    tab_id,
                    source_dir,
                    paths,
                } => {
                    let label = format!("Moving {} item(s) to Trash", paths.len());
                    let (task_id, cancel_flag) = self.state.tasks.insert_new(
                        TaskKind::Trash,
                        label,
                        paths.len(),
                        pane,
                        tab_id,
                        source_dir.clone(),
                    );
                    self.worker.send(IoCommand::TrashEntries {
                        task_id,
                        pane,
                        tab_id,
                        source_dir,
                        paths,
                        cancel_flag,
                    });
                }
                DialogAction::SubmitTransfer {
                    is_move,
                    source_pane,
                    source_tab_id,
                    source_dir,
                    target_dir,
                    sources,
                } => {
                    let kind = if is_move {
                        TaskKind::Move
                    } else {
                        TaskKind::Copy
                    };
                    let verb = if is_move { "Moving" } else { "Copying" };
                    let label = format!("{verb} {} item(s)", sources.len());
                    let (task_id, cancel_flag) = self.state.tasks.insert_new(
                        kind,
                        label,
                        sources.len(),
                        source_pane,
                        source_tab_id,
                        source_dir.clone(),
                    );
                    let cmd = if is_move {
                        IoCommand::MoveEntries {
                            task_id,
                            source_pane,
                            source_tab_id,
                            source_dir,
                            sources,
                            target_dir,
                            cancel_flag,
                        }
                    } else {
                        IoCommand::CopyEntries {
                            task_id,
                            source_pane,
                            source_tab_id,
                            source_dir,
                            sources,
                            target_dir,
                            cancel_flag,
                        }
                    };
                    self.worker.send(cmd);
                }
                DialogAction::ResolveConflict {
                    task_id,
                    resolution,
                } => {
                    self.worker.send(IoCommand::ResolveConflict {
                        task_id,
                        resolution,
                    });
                    if let Some((next_id, next_conflict)) = self.state.conflict_queue.pop_front() {
                        let rename_input = next_conflict.suggested_name.clone();
                        self.state.modal = Some(ActiveModal::Conflict {
                            task_id: next_id,
                            conflict: next_conflict,
                            rename_input,
                            rename_mode: false,
                            error: None,
                            just_opened: true,
                        });
                    }
                }
                DialogAction::SubmitBatchRename {
                    pane,
                    tab_id,
                    parent_dir,
                    plan,
                } => {
                    self.worker.send(IoCommand::BatchRename {
                        pane,
                        tab_id,
                        parent_dir,
                        plan,
                        cancel_flag: Arc::new(AtomicBool::new(false)),
                    });
                }
                DialogAction::CheckForUpdates => {
                    self.state.modal = Some(modal);
                    self.state.auto_restart_on_stage = false;
                    self.state.update_status = UpdateStatus::Checking;
                    let mirror = self.state.update_mirror_input.trim().to_string();
                    let mirror_prefix = if mirror.is_empty() {
                        None
                    } else {
                        Some(mirror)
                    };
                    self.worker
                        .send(IoCommand::CheckForUpdates { mirror_prefix });
                }
                DialogAction::StageAndInstallUpdate {
                    version,
                    url,
                    file_name,
                    restart_immediately,
                } => {
                    self.state.modal = Some(modal);
                    let cancel_flag = Arc::new(AtomicBool::new(false));
                    self.state.update_cancel = Some(cancel_flag.clone());
                    self.state.auto_restart_on_stage = restart_immediately;
                    self.state.update_status = UpdateStatus::Downloading {
                        downloaded: 0,
                        total: None,
                    };
                    let mirror = self.state.update_mirror_input.trim().to_string();
                    let mirror_prefix = if mirror.is_empty() {
                        None
                    } else {
                        Some(mirror)
                    };
                    self.worker.send(IoCommand::StageUpdate {
                        version,
                        url,
                        file_name,
                        mirror_prefix,
                        cancel_flag,
                    });
                }
                DialogAction::DownloadUpdate { url, file_name } => {
                    self.state.modal = Some(modal);
                    let cancel_flag = Arc::new(AtomicBool::new(false));
                    self.state.update_cancel = Some(cancel_flag.clone());
                    self.state.auto_restart_on_stage = false;
                    self.state.update_status = UpdateStatus::Downloading {
                        downloaded: 0,
                        total: None,
                    };
                    let dest_dir = platform::default_downloads_dir();
                    let mirror = self.state.update_mirror_input.trim().to_string();
                    let mirror_prefix = if mirror.is_empty() {
                        None
                    } else {
                        Some(mirror)
                    };
                    self.worker.send(IoCommand::DownloadUpdate {
                        url,
                        file_name,
                        dest_dir,
                        mirror_prefix,
                        cancel_flag,
                    });
                }
                DialogAction::CancelUpdateDownload => {
                    self.state.modal = Some(modal);
                    self.state.auto_restart_on_stage = false;
                    if let Some(flag) = &self.state.update_cancel {
                        flag.store(true, Ordering::Relaxed);
                    }
                }
                DialogAction::MirrorInputChanged => {
                    self.state.modal = Some(modal);
                    self.mark_state_dirty();
                }
                DialogAction::OpenUrl(url) => {
                    self.state.modal = Some(modal);
                    self.worker.send(IoCommand::OpenUrl { url });
                }
                DialogAction::RevealDownloadedUpdate(path) => {
                    self.state.modal = Some(modal);
                    let target = path.parent().map(PathBuf::from).unwrap_or(path);
                    self.worker.send(IoCommand::OpenFile { path: target });
                }
                DialogAction::RestartAndInstallUpdate(prepared) => {
                    self.restart_and_install_update(prepared, ui.ctx());
                }
                DialogAction::SavePreviewSettings(new_settings) => {
                    let clamped = new_settings.clamped();
                    self.state.preview.markdown_raw_mode = !clamped.markdown_default_rendered;
                    self.state.preview_settings = clamped;
                    self.mark_state_dirty();
                    self.reload_active_preview();
                }
                DialogAction::RefreshFfmpegStatus(dir) => {
                    let mut updated = modal;
                    if let ActiveModal::PreviewSettings {
                        ref mut ffmpeg_status,
                        ..
                    } = updated
                    {
                        *ffmpeg_status = probe_ffmpeg_status(&dir);
                    }
                    self.state.modal = Some(updated);
                }
                DialogAction::HotlistNavigate(path) => {
                    let side = self.state.active_side;
                    self.navigate_to(side, path);
                }
                DialogAction::HotlistAddFavorite(path) => {
                    let label = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| path.to_string_lossy().into_owned());
                    if self.state.sidebar.add_favorite(label, path) {
                        self.mark_state_dirty();
                        self.state.status_message = Some("已将当前目录加入个人收藏".to_string());
                    }
                }
                DialogAction::CopyTextToClipboard(text) => {
                    ctx.copy_text(text);
                    self.state.status_message = Some("路径已复制到剪贴板".to_string());
                    self.state.modal = Some(modal);
                }
                DialogAction::SubmitCreateArchive {
                    source_pane,
                    source_tab_id,
                    sources,
                    output_path,
                    format,
                } => {
                    let source_dir = output_path
                        .parent()
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from("."));
                    let label = format!("Compressing {} item(s)", sources.len());
                    let (task_id, cancel_flag) = self.state.tasks.insert_new(
                        TaskKind::Archive,
                        label,
                        sources.len(),
                        source_pane,
                        source_tab_id,
                        source_dir,
                    );
                    self.worker.send(IoCommand::CreateArchive {
                        task_id,
                        sources,
                        output_path,
                        format,
                        cancel_flag,
                    });
                }
                DialogAction::SubmitNewFile {
                    pane,
                    tab_id,
                    parent_dir,
                    name,
                } => {
                    self.worker.send(IoCommand::CreateFile {
                        pane,
                        tab_id,
                        parent_dir,
                        name,
                    });
                }
                DialogAction::SubmitPermanentDelete {
                    pane,
                    tab_id,
                    source_dir,
                    paths,
                } => {
                    let label = format!("Permanently deleting {} item(s)", paths.len());
                    let (task_id, cancel_flag) = self.state.tasks.insert_new(
                        TaskKind::Trash,
                        label,
                        paths.len(),
                        pane,
                        tab_id,
                        source_dir.clone(),
                    );
                    self.worker.send(IoCommand::PermanentDeleteEntries {
                        task_id,
                        pane,
                        tab_id,
                        source_dir,
                        paths,
                        cancel_flag,
                    });
                }
            }
        }

        self.sync_preview_cursor();
        if self.state.preview.has_pending_debounce() {
            ui.ctx().request_repaint_after(Duration::from_millis(105));
        }
        self.sync_watched_dirs();
    }
}

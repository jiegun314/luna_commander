use crate::io::archive::{extract_archive_entries, read_archive_dir};
use crate::io::preview::{load_preview_with_settings, run_video_stream};
use crate::io::rename::execute_batch_rename;
use crate::io::search::{run_search, SearchParams};
use crate::io::watcher::DirWatcherHandle;
use crate::io::{archive, dir, ops, platform, ConflictResolution, IoCommand, IoEvent, TransferMode};
use crate::state::persist::save_state_to_dir;
use crossbeam_channel::{Receiver, Sender};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Handle to the background filesystem worker pool.
///
/// Lightweight directory/metadata commands run on `luna-io-worker`, while
/// long-running Copy/Move/Trash tasks run on dedicated threads so browsing
/// remains responsive.
pub struct IoWorker {
    cmd_tx: Sender<IoCommand>,
    event_rx: Receiver<IoEvent>,
    event_tx: Sender<IoEvent>,
    ctx: egui::Context,
    conflict_senders: Arc<Mutex<HashMap<u64, Sender<ConflictResolution>>>>,
    dir_watcher: DirWatcherHandle,
}

impl IoWorker {
    /// Spawns the lightweight background I/O thread holding a cloned `egui::Context`
    /// so it can wake the UI only when new events are emitted.
    pub fn spawn(ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded::<IoCommand>();
        let (event_tx, event_rx) = crossbeam_channel::unbounded::<IoEvent>();
        let conflict_senders = Arc::new(Mutex::new(HashMap::new()));

        let worker_event_tx = event_tx.clone();
        let worker_ctx = ctx.clone();

        std::thread::Builder::new()
            .name("luna-io-worker".to_string())
            .spawn(move || {
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        IoCommand::ReadDir { pane, tab_id, path } => {
                            let result = dir::read_dir_entries(&path);
                            let disk_space = platform::disk_space_info(&path);
                            let _ = worker_event_tx.send(IoEvent::DirLoaded {
                                pane,
                                tab_id,
                                path,
                                result,
                                disk_space,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::ResolveAndNavigate {
                            pane,
                            tab_id,
                            raw_input,
                        } => {
                            let home = directories::UserDirs::new()
                                .map(|u| u.home_dir().to_path_buf());
                            let result =
                                dir::resolve_user_path_input(&raw_input, home.as_deref());
                            let _ = worker_event_tx.send(IoEvent::PathResolved {
                                pane,
                                tab_id,
                                result,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::OpenFile { path } => {
                            if let Err(message) = platform::open_with_system(&path) {
                                let _ = worker_event_tx.send(IoEvent::ActionError { message });
                                worker_ctx.request_repaint();
                            }
                        }
                        IoCommand::OpenUrl { url } => {
                            if let Err(message) = platform::open_url(&url) {
                                let _ = worker_event_tx.send(IoEvent::ActionError { message });
                                worker_ctx.request_repaint();
                            }
                        }
                        IoCommand::CheckForUpdates { mirror_prefix } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let result =
                                    crate::io::updater::check_for_updates(mirror_prefix.as_deref());
                                let _ = tx.send(IoEvent::UpdateCheckFinished { result });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::DownloadUpdate {
                            url,
                            file_name,
                            dest_dir,
                            mirror_prefix,
                            cancel_flag,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let mut last_emit = std::time::Instant::now()
                                    .checked_sub(std::time::Duration::from_secs(1))
                                    .unwrap_or_else(std::time::Instant::now);
                                let result = crate::io::updater::download_release_asset(
                                    &url,
                                    mirror_prefix.as_deref(),
                                    &dest_dir,
                                    &file_name,
                                    &cancel_flag,
                                    |downloaded, total| {
                                        let now = std::time::Instant::now();
                                        if now.duration_since(last_emit).as_millis() >= 80
                                            || total == Some(downloaded)
                                        {
                                            last_emit = now;
                                            let _ = tx.send(IoEvent::UpdateDownloadProgress {
                                                downloaded,
                                                total,
                                            });
                                            ctx.request_repaint();
                                        }
                                    },
                                );
                                let _ = tx.send(IoEvent::UpdateDownloadFinished { result });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::StageUpdate {
                            version,
                            url,
                            file_name,
                            mirror_prefix,
                            cancel_flag,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let mut last_emit = std::time::Instant::now()
                                    .checked_sub(std::time::Duration::from_secs(1))
                                    .unwrap_or_else(std::time::Instant::now);
                                let mut emitted_extracting = false;
                                let ver_for_progress = version.clone();
                                let result = crate::io::updater::download_and_stage_release(
                                    &version,
                                    &url,
                                    &file_name,
                                    mirror_prefix.as_deref(),
                                    &cancel_flag,
                                    |downloaded, total| {
                                        let now = std::time::Instant::now();
                                        if now.duration_since(last_emit).as_millis() >= 80
                                            || total == Some(downloaded)
                                        {
                                            last_emit = now;
                                            let _ = tx.send(IoEvent::UpdateDownloadProgress {
                                                downloaded,
                                                total,
                                            });
                                            if total.is_some_and(|t| t > 0 && downloaded >= t)
                                                && !emitted_extracting
                                            {
                                                emitted_extracting = true;
                                                let _ = tx.send(IoEvent::UpdateExtracting {
                                                    version: ver_for_progress.clone(),
                                                });
                                            }
                                            ctx.request_repaint();
                                        }
                                    },
                                );
                                let _ = tx.send(IoEvent::UpdateStageFinished { result });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::CheckAndStageSilentUpdate {
                            mirror_prefix,
                            cancel_flag,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let result = crate::io::updater::stage_silent_update(
                                    mirror_prefix.as_deref(),
                                    &cancel_flag,
                                );
                                let _ = tx.send(IoEvent::SilentUpdateStaged { result });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::CreateDir {
                            pane,
                            tab_id,
                            parent_dir,
                            name,
                        } => {
                            let result = ops::create_dir(&parent_dir, &name);
                            let _ = worker_event_tx.send(IoEvent::CreateDirFinished {
                                pane,
                                tab_id,
                                parent_dir,
                                result,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::CreateFile {
                            pane,
                            tab_id,
                            parent_dir,
                            name,
                        } => {
                            let result = ops::create_empty_file(&parent_dir, &name);
                            let _ = worker_event_tx.send(IoEvent::CreateDirFinished {
                                pane,
                                tab_id,
                                parent_dir,
                                result,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::RenameEntry {
                            pane,
                            tab_id,
                            from,
                            new_name,
                        } => {
                            let parent_dir = from
                                .parent()
                                .map(|p| p.to_path_buf())
                                .unwrap_or_else(PathBuf::new);
                            let result = ops::rename_entry(&from, &new_name);
                            let _ = worker_event_tx.send(IoEvent::RenameFinished {
                                pane,
                                tab_id,
                                parent_dir,
                                result,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::SaveAppState {
                            config_dir,
                            snapshot,
                        } => {
                            let _ = save_state_to_dir(&config_dir, &snapshot);
                        }
                        IoCommand::ReadNetworkInfo => {
                            let info = platform::read_network_info();
                            let _ = worker_event_tx.send(IoEvent::NetworkInfoLoaded(info));
                            worker_ctx.request_repaint();
                        }
                        IoCommand::LoadPreview {
                            request_id,
                            path,
                            settings,
                        } => {
                            let content = load_preview_with_settings(&path, &settings);
                            let _ = worker_event_tx.send(IoEvent::PreviewLoaded {
                                request_id,
                                path,
                                content,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::LoadPdfPage {
                            request_id,
                            path,
                            page,
                            max_dimension,
                        } => {
                            let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                            let content =
                                crate::io::preview::load_pdf_preview(&path, file_size, page, max_dimension);
                            let _ = worker_event_tx.send(IoEvent::PreviewLoaded {
                                request_id,
                                path,
                                content,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::LoadArchivePreviewDir {
                            request_id,
                            archive_path,
                            inner_dir,
                        } => {
                            let file_size = std::fs::metadata(&archive_path)
                                .map(|m| m.len())
                                .unwrap_or(0);
                            let content = crate::io::preview::load_archive_preview_dir(
                                &archive_path,
                                &inner_dir,
                                file_size,
                            );
                            let _ = worker_event_tx.send(IoEvent::PreviewLoaded {
                                request_id,
                                path: archive_path,
                                content,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::LoadThumbnail {
                            path,
                            max_dimension,
                            custom_ffmpeg_dir,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                                let image = if crate::io::preview::is_supported_image_extension(&path) {
                                    match crate::io::preview::load_image_preview_with_options(
                                        &path,
                                        file_size,
                                        40 * 1024 * 1024,
                                        max_dimension.clamp(64, 256),
                                        true,
                                        false,
                                    ) {
                                        crate::io::preview::PreviewContent::Image {
                                            width,
                                            height,
                                            rgba,
                                            ..
                                        } if width > 0 && height > 0 && !rgba.is_empty() => {
                                            Some((width, height, rgba))
                                        }
                                        _ => None,
                                    }
                                } else if crate::io::preview::is_supported_pdf_extension(&path) {
                                    match crate::io::preview::load_pdf_preview(
                                        &path,
                                        file_size,
                                        1,
                                        max_dimension.clamp(64, 256),
                                    ) {
                                        crate::io::preview::PreviewContent::Pdf {
                                            width,
                                            height,
                                            rgba,
                                            ..
                                        } if width > 0 && height > 0 && !rgba.is_empty() => {
                                            Some((width, height, rgba))
                                        }
                                        _ => None,
                                    }
                                } else if crate::io::preview::is_video_file(&path) {
                                    crate::io::preview::load_video_thumbnail(
                                        &path,
                                        max_dimension.clamp(64, 256),
                                        &custom_ffmpeg_dir,
                                    )
                                } else {
                                    None
                                };
                                let _ = tx.send(IoEvent::ThumbnailLoaded { path, image });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::BatchRename {
                            pane,
                            tab_id,
                            parent_dir,
                            plan,
                            cancel_flag,
                        } => {
                            let summary = execute_batch_rename(&plan, &cancel_flag);
                            let _ = worker_event_tx.send(IoEvent::BatchRenameFinished {
                                pane,
                                tab_id,
                                parent_dir,
                                summary,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::ReadArchiveDir {
                            pane,
                            tab_id,
                            archive_path,
                            inner_dir,
                        } => {
                            let result = read_archive_dir(&archive_path, &inner_dir);
                            let disk_space = platform::disk_space_info(&archive_path);
                            let _ = worker_event_tx.send(IoEvent::ArchiveDirLoaded {
                                pane,
                                tab_id,
                                archive_path,
                                inner_dir,
                                result,
                                disk_space,
                            });
                            worker_ctx.request_repaint();
                        }
                        IoCommand::PermanentDeleteEntries {
                            task_id,
                            pane,
                            tab_id,
                            source_dir,
                            paths,
                            cancel_flag,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let summary = ops::permanent_delete_entries(
                                    &paths,
                                    &cancel_flag,
                                    |completed, total, current_item| {
                                        let _ = tx.send(IoEvent::TaskProgress {
                                            task_id,
                                            completed,
                                            total,
                                            bytes_done: 0,
                                            bytes_total: 0,
                                            current_item: current_item.map(str::to_string),
                                        });
                                        ctx.request_repaint();
                                    },
                                );
                                let _ = tx.send(IoEvent::TrashFinished {
                                    task_id,
                                    pane,
                                    tab_id,
                                    source_dir,
                                    summary,
                                });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::OpenTerminal { path } => {
                            if let Err(message) = platform::open_terminal_in_dir(&path) {
                                let _ = worker_event_tx.send(IoEvent::ActionError { message });
                                worker_ctx.request_repaint();
                            }
                        }
                        IoCommand::LoadAppIcon { path } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let icon = platform::extract_app_icon_rgba(&path, 64);
                                let _ = tx.send(IoEvent::AppIconLoaded { path, icon });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::InspectProperties {
                            request_id,
                            path,
                            cancel_flag,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let result = ops::compute_entry_properties(&path, &cancel_flag);
                                let _ = tx.send(IoEvent::PropertiesLoaded { request_id, result });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::CalculateDirSizes {
                            pane,
                            tab_id,
                            targets,
                            cancel_flag,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            std::thread::spawn(move || {
                                let mut sizes = Vec::new();
                                for target in targets {
                                    if cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                        break;
                                    }
                                    if target.is_dir() {
                                        let (bytes, cancelled) =
                                            ops::compute_dir_size(&target, &cancel_flag);
                                        if !cancelled {
                                            sizes.push((target, bytes));
                                        }
                                    }
                                }
                                let _ = tx.send(IoEvent::DirSizesCalculated {
                                    pane,
                                    tab_id,
                                    sizes,
                                });
                                ctx.request_repaint();
                            });
                        }
                        IoCommand::CreateArchive {
                            task_id,
                            sources,
                            output_path,
                            format,
                            cancel_flag,
                        } => {
                            let tx = worker_event_tx.clone();
                            let ctx = worker_ctx.clone();
                            let output_dir = output_path
                                .parent()
                                .map(std::path::Path::to_path_buf)
                                .unwrap_or_else(|| PathBuf::from("."));
                            std::thread::spawn(move || {
                                let result = archive::create_archive(
                                    &sources,
                                    &output_path,
                                    format,
                                    &cancel_flag,
                                    |completed, total, item| {
                                        let _ = tx.send(IoEvent::TaskProgress {
                                            task_id,
                                            completed,
                                            total,
                                            bytes_done: 0,
                                            bytes_total: 0,
                                            current_item: item.map(str::to_string),
                                        });
                                        ctx.request_repaint();
                                    },
                                );
                                let _ = tx.send(IoEvent::CreateArchiveFinished {
                                    task_id,
                                    output_dir,
                                    result,
                                });
                                ctx.request_repaint();
                            });
                        }
                        _ => {}
                    }
                }
            })
            .expect("failed to spawn luna-io-worker thread");

        let dir_watcher = DirWatcherHandle::spawn(event_tx.clone(), ctx.clone());

        Self {
            cmd_tx,
            event_rx,
            event_tx,
            ctx,
            conflict_senders,
            dir_watcher,
        }
    }

    /// Sends a command to the background worker or spawns a dedicated task thread.
    pub fn send(&self, cmd: IoCommand) {
        match cmd {
            IoCommand::ResolveConflict {
                task_id,
                resolution,
            } => {
                if let Ok(mut map) = self.conflict_senders.lock()
                    && let Some(tx) = map.remove(&task_id)
                {
                    let _ = tx.send(resolution);
                }
            }
            IoCommand::TrashEntries {
                task_id,
                pane,
                tab_id,
                source_dir,
                paths,
                cancel_flag,
            } => {
                let event_tx = self.event_tx.clone();
                let ctx = self.ctx.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("luna-trash-{task_id}"))
                    .spawn(move || {
                        let mut backend = ops::SystemTrashBackend;
                        let summary = ops::trash_entries_with_backend(
                            &paths,
                            &cancel_flag,
                            &mut backend,
                            |completed, total, current_item| {
                                let _ = event_tx.send(IoEvent::TaskProgress {
                                    task_id,
                                    completed,
                                    total,
                                    bytes_done: 0,
                                    bytes_total: 0,
                                    current_item,
                                });
                                ctx.request_repaint();
                            },
                        );
                        let _ = event_tx.send(IoEvent::TrashFinished {
                            task_id,
                            pane,
                            tab_id,
                            source_dir,
                            summary,
                        });
                        ctx.request_repaint();
                    });
            }
            IoCommand::CopyEntries {
                task_id,
                source_pane,
                source_tab_id,
                source_dir,
                sources,
                target_dir,
                cancel_flag,
            } => {
                self.spawn_transfer(
                    TransferMode::Copy,
                    task_id,
                    source_pane,
                    source_tab_id,
                    source_dir,
                    sources,
                    target_dir,
                    cancel_flag,
                );
            }
            IoCommand::MoveEntries {
                task_id,
                source_pane,
                source_tab_id,
                source_dir,
                sources,
                target_dir,
                cancel_flag,
            } => {
                self.spawn_transfer(
                    TransferMode::Move,
                    task_id,
                    source_pane,
                    source_tab_id,
                    source_dir,
                    sources,
                    target_dir,
                    cancel_flag,
                );
            }
            IoCommand::StartSearch {
                search_id,
                root_dir,
                query,
                case_sensitive,
                include_hidden,
                max_results,
                cancel_flag,
            } => {
                let event_tx = self.event_tx.clone();
                let ctx = self.ctx.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("luna-search-{search_id}"))
                    .spawn(move || {
                        let params = SearchParams {
                            root_dir,
                            query,
                            case_sensitive,
                            include_hidden,
                            max_results,
                        };
                        let summary = run_search(&params, &cancel_flag, |items, scanned_count| {
                            let _ = event_tx.send(IoEvent::SearchBatch {
                                search_id,
                                items,
                                scanned_count,
                            });
                            ctx.request_repaint();
                        });
                        let _ = event_tx.send(IoEvent::SearchFinished { search_id, summary });
                        ctx.request_repaint();
                    });
            }
            IoCommand::SyncWatchedDirs { dirs } => {
                self.dir_watcher.sync_dirs(dirs);
            }
            IoCommand::StartVideoPlayback {
                params,
                cancel_flag,
                frame_slot,
            } => {
                let event_tx = self.event_tx.clone();
                let ctx = self.ctx.clone();
                let session_id = params.session_id;
                let _ = std::thread::Builder::new()
                    .name(format!("luna-video-{session_id}"))
                    .spawn(move || {
                        let res = run_video_stream(&params, &cancel_flag, &frame_slot, || {
                            ctx.request_repaint();
                        });
                        if !cancel_flag.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = event_tx.send(IoEvent::VideoPlaybackFinished {
                                session_id,
                                error: res.err(),
                            });
                            ctx.request_repaint();
                        }
                    });
            }
            IoCommand::ExtractArchive {
                task_id,
                archive_path,
                inner_dir,
                selected_inner_paths,
                dest_dir,
                cancel_flag,
            } => {
                let event_tx = self.event_tx.clone();
                let ctx = self.ctx.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("luna-extract-{task_id}"))
                    .spawn(move || {
                        let summary = extract_archive_entries(
                            &archive_path,
                            &inner_dir,
                            &selected_inner_paths,
                            &dest_dir,
                            &cancel_flag,
                            |completed, total, current_item| {
                                let _ = event_tx.send(IoEvent::TaskProgress {
                                    task_id,
                                    completed,
                                    total,
                                    bytes_done: 0,
                                    bytes_total: 0,
                                    current_item,
                                });
                                ctx.request_repaint();
                            },
                        );
                        let _ = event_tx.send(IoEvent::ExtractFinished {
                            task_id,
                            dest_dir,
                            summary,
                        });
                        ctx.request_repaint();
                    });
            }
            other => {
                let _ = self.cmd_tx.send(other);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_transfer(
        &self,
        mode: TransferMode,
        task_id: u64,
        source_pane: crate::state::PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        cancel_flag: Arc<AtomicBool>,
    ) {
        let event_tx = self.event_tx.clone();
        let ctx = self.ctx.clone();
        let conflict_senders = Arc::clone(&self.conflict_senders);

        let _ = std::thread::Builder::new()
            .name(format!("luna-transfer-{task_id}"))
            .spawn(move || {
                let summary = ops::transfer_entries(
                    mode,
                    &sources,
                    &target_dir,
                    &cancel_flag,
                    |prog| {
                        let _ = event_tx.send(IoEvent::TaskProgress {
                            task_id,
                            completed: prog.files_done,
                            total: prog.files_total,
                            bytes_done: prog.bytes_done,
                            bytes_total: prog.bytes_total,
                            current_item: prog.current_item,
                        });
                        ctx.request_repaint();
                    },
                    |conflict| {
                        let (res_tx, res_rx) = crossbeam_channel::bounded(1);
                        if let Ok(mut map) = conflict_senders.lock() {
                            map.insert(task_id, res_tx);
                        }
                        let _ = event_tx.send(IoEvent::TaskConflict { task_id, conflict });
                        ctx.request_repaint();
                        res_rx.recv().unwrap_or(ConflictResolution::CancelTask)
                    },
                );

                if let Ok(mut map) = conflict_senders.lock() {
                    map.remove(&task_id);
                }

                let _ = event_tx.send(IoEvent::TransferFinished {
                    task_id,
                    source_pane,
                    source_tab_id,
                    source_dir,
                    target_dir,
                    summary,
                });
                ctx.request_repaint();
            });
    }

    /// Non-blocking drain of all pending `IoEvent` messages.
    pub fn try_recv(&self) -> Option<IoEvent> {
        self.event_rx.try_recv().ok()
    }
}

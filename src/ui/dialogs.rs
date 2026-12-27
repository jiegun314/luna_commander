use crate::io::archive::ArchiveFormat;
use crate::io::ops::validate_entry_name;
use crate::io::rename::{build_rename_plan, RenameItemStatus, RenamePlan};
use crate::io::updater::{InstallTarget, PreparedUpdate, GITHUB_OWNER, GITHUB_REPO};
use crate::io::ConflictResolution;
use crate::state::persist::{PreviewSettings, ThemeMode};
use crate::state::{ActiveModal, PaneSide, UpdateStatus};
use crate::ui::icons::lucide_family;
use crate::ui::pane_view::{format_bytes, format_modified};
use crate::ui::theme::{current_accent_color, modal_style, ModalStyle};
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, CornerRadius, Key, Modifiers};
use lucide_icons::Icon;
use std::path::PathBuf;

const APP_ICON_BYTES: &[u8] = include_bytes!("../../assets/Luna_Commander_Icon.jpeg");

/// Safely decodes raw image bytes into an `egui::ColorImage`.
/// Returns `None` on empty or invalid image data without panicking.
pub fn decode_app_icon_color_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    if bytes.is_empty() {
        return None;
    }
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    if size[0] == 0 || size[1] == 0 {
        return None;
    }
    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// Applies a macOS-standard icon inset (824/1024) and rounded-corner alpha mask
/// to a decoded image so Dock/taskbar icons match native macOS proportions.
pub fn format_app_icon_rgba(img: &image::DynamicImage, target_size: u32) -> Option<egui::IconData> {
    if target_size == 0 || img.width() == 0 || img.height() == 0 {
        return None;
    }
    // macOS HIG: 824x824 body centered in 1024x1024 canvas with ~185px corner radius.
    let body_size = ((target_size as f32) * (824.0 / 1024.0)).round().max(1.0) as u32;
    let margin = (target_size - body_size) / 2;
    let resized = img
        .resize_exact(body_size, body_size, image::imageops::FilterType::Lanczos3)
        .to_rgba8();

    let mut canvas = vec![0u8; (target_size * target_size * 4) as usize];
    let half = body_size as f32 * 0.5;
    let radius = (body_size as f32) * (185.0 / 824.0);
    let inner_half = (half - radius).max(0.0);

    for y in 0..body_size {
        for x in 0..body_size {
            let px = (x as f32 + 0.5) - half;
            let py = (y as f32 + 0.5) - half;
            let qx = px.abs() - inner_half;
            let qy = py.abs() - inner_half;
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let coverage = (0.75 - dist).clamp(0.0, 1.5) / 1.5;
            if coverage <= 0.0 {
                continue;
            }
            let src = resized.get_pixel(x, y);
            let alpha = ((src[3] as f32) * coverage).round().clamp(0.0, 255.0) as u8;
            let dst_idx = (((y + margin) * target_size + (x + margin)) * 4) as usize;
            canvas[dst_idx] = src[0];
            canvas[dst_idx + 1] = src[1];
            canvas[dst_idx + 2] = src[2];
            canvas[dst_idx + 3] = alpha;
        }
    }

    Some(egui::IconData {
        rgba: canvas,
        width: target_size,
        height: target_size,
    })
}

/// Decodes the bundled application icon into `egui::IconData` for the OS Dock/taskbar/window.
pub fn load_app_icon_data() -> Option<egui::IconData> {
    if APP_ICON_BYTES.is_empty() {
        return None;
    }
    let img = image::load_from_memory(APP_ICON_BYTES).ok()?;
    format_app_icon_rgba(&img, 512)
}

fn about_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let key = egui::Id::unique("luna_about_app_icon_tex");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(key)) {
        return cached;
    }
    let handle = decode_app_icon_color_image(APP_ICON_BYTES)
        .map(|color_img| ctx.load_texture("luna_app_icon", color_img, egui::TextureOptions::LINEAR));
    ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
    handle
}

/// Actions returned by an active modal dialog.
#[derive(Debug, Clone)]
pub enum DialogAction {
    None,
    Cancel,
    SubmitMkdir {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        name: String,
    },
    SubmitNewFile {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        name: String,
    },
    SubmitPermanentDelete {
        pane: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        paths: Vec<PathBuf>,
    },
    SubmitRename {
        pane: PaneSide,
        tab_id: u64,
        from: PathBuf,
        new_name: String,
    },
    SubmitTrash {
        pane: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        paths: Vec<PathBuf>,
    },
    SubmitTransfer {
        is_move: bool,
        source_pane: PaneSide,
        source_tab_id: u64,
        source_dir: PathBuf,
        target_dir: PathBuf,
        sources: Vec<PathBuf>,
    },
    ResolveConflict {
        task_id: u64,
        resolution: ConflictResolution,
    },
    SubmitBatchRename {
        pane: PaneSide,
        tab_id: u64,
        parent_dir: PathBuf,
        plan: RenamePlan,
    },
    CheckForUpdates,
    StageAndInstallUpdate {
        version: String,
        url: String,
        file_name: String,
        restart_immediately: bool,
    },
    DownloadUpdate {
        url: String,
        file_name: String,
    },
    CancelUpdateDownload,
    MirrorInputChanged,
    OpenUrl(String),
    RevealDownloadedUpdate(PathBuf),
    RestartAndInstallUpdate(PreparedUpdate),
    SavePreviewSettings(PreviewSettings),
    RefreshFfmpegStatus(String),
    HotlistNavigate(PathBuf),
    HotlistAddFavorite(PathBuf),
    CopyTextToClipboard(String),
    SubmitCreateArchive {
        source_pane: PaneSide,
        source_tab_id: u64,
        sources: Vec<PathBuf>,
        output_path: PathBuf,
        format: ArchiveFormat,
    },
}

/// Renders the currently active modal dialog (if any) with live online update state.
pub fn render_modal(
    ctx: &egui::Context,
    modal: &mut ActiveModal,
    update_status: &UpdateStatus,
    install_target: &InstallTarget,
    update_mirror_input: &mut String,
) -> DialogAction {
    let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if esc_pressed {
        surrender_current_focus(ctx);
        match modal {
            ActiveModal::Conflict { task_id, .. } => {
                return DialogAction::ResolveConflict {
                    task_id: *task_id,
                    resolution: ConflictResolution::CancelTask,
                };
            }
            ActiveModal::Properties { cancel_flag, .. } => {
                cancel_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                return DialogAction::Cancel;
            }
            _ => return DialogAction::Cancel,
        }
    }

    let enter_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    let style = active_modal_style(ctx);

    let width = match modal {
        ActiveModal::MultiRename { .. } => 640.0,
        ActiveModal::PreviewSettings { .. } => 640.0,
        ActiveModal::Conflict { .. } => 580.0,
        ActiveModal::ShortcutsHelp => 560.0,
        ActiveModal::About => 540.0,
        ActiveModal::Hotlist { .. } => 500.0,
        ActiveModal::Properties { .. } => 500.0,
        ActiveModal::CreateArchive { .. } => 480.0,
        ActiveModal::ConfirmTrash { .. }
        | ActiveModal::ConfirmPermanentDelete { .. }
        | ActiveModal::ConfirmTransfer { .. } => 440.0,
        ActiveModal::ConfirmDropTransfer { .. } => 460.0,
        ActiveModal::Mkdir { .. } | ActiveModal::NewFile { .. } | ActiveModal::Rename { .. } => {
            420.0
        }
    };

    let mut action = DialogAction::None;

    show_macos_modal(ctx, &style, width, |ui| match modal {
            ActiveModal::Mkdir {
                pane,
                tab_id,
                parent_dir,
                input,
                error,
                just_opened,
            } => {
                let mut confirm = enter_pressed;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::FolderPlus,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(340.0);
                        modal_title(ui, &style, crate::ui::i18n::t(ctx, "新建文件夹", "New Folder"));
                        ui.add_space(4.0);
                        modal_desc(ui, &style, &parent_dir.display().to_string());
                        ui.add_space(10.0);

                        let output = crate::ui::centered_singleline(input)
                            .desired_width(ui.available_width())
                            .hint_text(crate::ui::i18n::t(ctx, "文件夹名称", "Folder name"))
                            .show(ui);

                        if *just_opened {
                            output.response.request_focus();
                            *just_opened = false;
                        }

                        if let Some(err_msg) = error.as_deref() {
                            ui.add_space(6.0);
                            ui.colored_label(Color32::from_rgb(235, 95, 95), err_msg);
                        }
                    });
                });

                ui.add_space(18.0);
                modal_button_row(ui, |ui| {
                    if ui.add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "创建", "Create"))).clicked() {
                        confirm = true;
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                        cancel = true;
                    }
                });

                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if confirm {
                    match validate_entry_name(input) {
                        Ok(valid) => {
                            surrender_current_focus(ctx);
                            action = DialogAction::SubmitMkdir {
                                pane: *pane,
                                tab_id: *tab_id,
                                parent_dir: parent_dir.clone(),
                                name: valid.to_string(),
                            };
                        }
                        Err(msg) => {
                            *error = Some(msg);
                        }
                    }
                }
            }
            ActiveModal::Rename {
                pane,
                tab_id,
                from,
                is_dir,
                input,
                error,
                just_opened,
            } => {
                let original_name = from
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut confirm = enter_pressed;
                let mut cancel = false;

                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::Pencil,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(340.0);
                        let title = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("重命名 “{original_name}”")
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("Rename “{original_name}”")
                            }
                        };
                        modal_title(ui, &style, &title);
                        ui.add_space(10.0);

                        let mut output = crate::ui::centered_singleline(input)
                            .desired_width(ui.available_width())
                            .hint_text(crate::ui::i18n::t(ctx, "新名称", "New name"))
                            .show(ui);

                        if *just_opened {
                            output.response.request_focus();
                            let end_chars = initial_selection_char_len(input, *is_dir);
                            output.state.cursor.set_char_range(Some(CCursorRange::two(
                                CCursor::new(0),
                                CCursor::new(end_chars),
                            )));
                            output.state.store(ctx, output.response.id);
                            *just_opened = false;
                        }

                        if let Some(err_msg) = error.as_deref() {
                            ui.add_space(6.0);
                            ui.colored_label(Color32::from_rgb(235, 95, 95), err_msg);
                        }
                    });
                });

                ui.add_space(18.0);
                modal_button_row(ui, |ui| {
                    if ui.add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "重命名", "Rename"))).clicked() {
                        confirm = true;
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                        cancel = true;
                    }
                });

                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if confirm {
                    match validate_entry_name(input) {
                        Ok(valid) => {
                            surrender_current_focus(ctx);
                            action = DialogAction::SubmitRename {
                                pane: *pane,
                                tab_id: *tab_id,
                                from: from.clone(),
                                new_name: valid.to_string(),
                            };
                        }
                        Err(msg) => {
                            *error = Some(msg);
                        }
                    }
                }
            }
            ActiveModal::ConfirmTrash {
                pane,
                tab_id,
                source_dir,
                paths,
            } => {
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::Trash2,
                        style.badge_destructive_bg,
                        style.badge_destructive_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(360.0);
                        if paths.len() == 1 {
                            let name = paths[0]
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| paths[0].to_string_lossy().into_owned());
                            let title = match crate::ui::i18n::current_language(ctx) {
                                crate::state::persist::Language::ZhCn => {
                                    format!("确定将 “{name}” 移入废纸篓吗？")
                                }
                                crate::state::persist::Language::EnUs => {
                                    format!("Move “{name}” to Trash?")
                                }
                            };
                            modal_title(ui, &style, &title);
                        } else {
                            let title = match crate::ui::i18n::current_language(ctx) {
                                crate::state::persist::Language::ZhCn => {
                                    format!("确定将这 {} 个项目移入废纸篓吗？", paths.len())
                                }
                                crate::state::persist::Language::EnUs => {
                                    format!("Move {} items to Trash?", paths.len())
                                }
                            };
                            modal_title(ui, &style, &title);
                            ui.add_space(6.0);
                            const PREVIEW_LIMIT: usize = 5;
                            for p in paths.iter().take(PREVIEW_LIMIT) {
                                let name = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.to_string_lossy().into_owned());
                                modal_desc(ui, &style, &format!("• {name}"));
                            }
                            if paths.len() > PREVIEW_LIMIT {
                                let extra = paths.len() - PREVIEW_LIMIT;
                                let more = match crate::ui::i18n::current_language(ctx) {
                                    crate::state::persist::Language::ZhCn => {
                                        format!("……以及另外 {extra} 项")
                                    }
                                    crate::state::persist::Language::EnUs => {
                                        format!("…and {extra} more items")
                                    }
                                };
                                modal_desc(ui, &style, &more);
                            }
                        }

                        ui.add_space(6.0);
                        modal_desc(ui, &style, crate::ui::i18n::t(ctx, "移入回收站。", "Move to Trash."));
                    });
                });

                ui.add_space(18.0);
                let mut confirm = enter_pressed;
                let mut cancel = false;
                modal_button_row(ui, |ui| {
                    if ui.add(modal_destructive_button(&style, crate::ui::i18n::t(ctx, "移入回收站", "Move to Trash"))).clicked() {
                        confirm = true;
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                        cancel = true;
                    }
                });

                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if confirm {
                    surrender_current_focus(ctx);
                    action = DialogAction::SubmitTrash {
                        pane: *pane,
                        tab_id: *tab_id,
                        source_dir: source_dir.clone(),
                        paths: paths.clone(),
                    };
                }
            }
            ActiveModal::ConfirmTransfer {
                is_move,
                source_pane,
                source_tab_id,
                source_dir,
                target_dir,
                sources,
            } => {
                let verb = if *is_move {
                    crate::ui::i18n::t(ctx, "移动", "Move")
                } else {
                    crate::ui::i18n::t(ctx, "复制", "Copy")
                };
                let badge_icon = if *is_move {
                    Icon::FolderInput
                } else {
                    Icon::Copy
                };
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        badge_icon,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(360.0);
                        let title = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("确定{verb} {} 个项目吗？", sources.len())
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("{verb} {} items?", sources.len())
                            }
                        };
                        modal_title(ui, &style, &title);
                        ui.add_space(6.0);
                        modal_desc(ui, &style, &format!("→ {}", target_dir.display()));
                    });
                });

                ui.add_space(18.0);
                let mut confirm = enter_pressed;
                let mut cancel = false;
                modal_button_row(ui, |ui| {
                    if ui.add(modal_primary_button(&style, verb)).clicked() {
                        confirm = true;
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                        cancel = true;
                    }
                });

                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if confirm {
                    surrender_current_focus(ctx);
                    action = DialogAction::SubmitTransfer {
                        is_move: *is_move,
                        source_pane: *source_pane,
                        source_tab_id: *source_tab_id,
                        source_dir: source_dir.clone(),
                        target_dir: target_dir.clone(),
                        sources: sources.clone(),
                    };
                }
            }
            ActiveModal::ConfirmDropTransfer {
                source_pane,
                source_tab_id,
                source_dir,
                target_dir,
                sources,
            } => {
                let title_text = if sources.len() == 1 {
                    let name = sources[0]
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| sources[0].display().to_string());
                    match crate::ui::i18n::current_language(ctx) {
                        crate::state::persist::Language::ZhCn => {
                            format!("将 “{name}” 复制或移动到目标位置？")
                        }
                        crate::state::persist::Language::EnUs => {
                            format!("Copy or move “{name}” to destination?")
                        }
                    }
                } else {
                    match crate::ui::i18n::current_language(ctx) {
                        crate::state::persist::Language::ZhCn => {
                            format!("将 {} 个项目复制或移动到目标位置？", sources.len())
                        }
                        crate::state::persist::Language::EnUs => {
                            format!("Copy or move {} items to destination?", sources.len())
                        }
                    }
                };
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::FolderInput,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(380.0);
                        modal_title(ui, &style, &title_text);
                        ui.add_space(6.0);
                        modal_desc(ui, &style, &format!("→ {}", target_dir.display()));
                    });
                });

                ui.add_space(18.0);
                let mut chosen_move: Option<bool> = if enter_pressed { Some(false) } else { None };
                let mut cancel = false;
                modal_button_row(ui, |ui| {
                    if ui.add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "复制", "Copy"))).clicked() {
                        chosen_move = Some(false);
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "移动", "Move"))).clicked() {
                        chosen_move = Some(true);
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                        cancel = true;
                    }
                });

                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if let Some(is_move) = chosen_move {
                    surrender_current_focus(ctx);
                    action = DialogAction::SubmitTransfer {
                        is_move,
                        source_pane: *source_pane,
                        source_tab_id: *source_tab_id,
                        source_dir: source_dir.clone(),
                        target_dir: target_dir.clone(),
                        sources: sources.clone(),
                    };
                }
            }
            ActiveModal::Conflict {
                task_id,
                conflict,
                rename_input,
                rename_mode,
                error,
                just_opened,
            } => {
                let kind_label = if conflict.is_dir {
                    crate::ui::i18n::t(ctx, "文件夹", "folder")
                } else {
                    crate::ui::i18n::t(ctx, "文件", "file")
                };
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::TriangleAlert,
                        style.badge_destructive_bg,
                        style.badge_destructive_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(390.0);
                        let title = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("目标位置已存在同名{kind_label}")
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("A {kind_label} with the same name already exists")
                            }
                        };
                        modal_title(ui, &style, &title);
                        ui.add_space(4.0);
                        modal_desc(ui, &style, conflict.target_path.to_string_lossy().as_ref());
                    });
                });
                ui.add_space(12.0);

                let folder_tag = crate::ui::i18n::t(ctx, "<文件夹>", "<Folder>");
                let size_prefix = crate::ui::i18n::t(ctx, "大小: ", "Size: ");
                let mod_prefix = crate::ui::i18n::t(ctx, "修改时间: ", "Modified: ");
                ui.columns(2, |cols| {
                    cols[0].group(|ui| {
                        ui.strong(crate::ui::i18n::t(ctx, "来源", "Source"));
                        ui.weak(conflict.source_path.to_string_lossy().as_ref());
                        ui.label(format!(
                            "{size_prefix}{}",
                            conflict
                                .source_size
                                .map(format_bytes)
                                .unwrap_or_else(|| folder_tag.to_string())
                        ));
                        ui.label(format!(
                            "{mod_prefix}{}",
                            format_modified(conflict.source_modified)
                        ));
                    });
                    cols[1].group(|ui| {
                        ui.strong(crate::ui::i18n::t(ctx, "目标", "Destination"));
                        ui.label(format!(
                            "{size_prefix}{}",
                            conflict
                                .target_size
                                .map(format_bytes)
                                .unwrap_or_else(|| folder_tag.to_string())
                        ));
                        ui.label(format!(
                            "{mod_prefix}{}",
                            format_modified(conflict.target_modified)
                        ));
                    });
                });

                ui.add_space(14.0);

                if *rename_mode {
                    let output = crate::ui::centered_singleline(rename_input)
                        .desired_width(ui.available_width())
                        .hint_text(crate::ui::i18n::t(ctx, "新名称", "New name"))
                        .show(ui);

                    if *just_opened {
                        output.response.request_focus();
                        *just_opened = false;
                    }

                    if let Some(err_msg) = error.as_deref() {
                        ui.add_space(6.0);
                        ui.colored_label(Color32::from_rgb(235, 95, 95), err_msg);
                    }

                    ui.add_space(16.0);
                    let mut submit_rename = enter_pressed;
                    modal_button_row(ui, |ui| {
                        if ui.add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "应用重命名", "Apply Rename"))).clicked() {
                            submit_rename = true;
                        }
                        ui.add_space(8.0);
                        if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "建议名称", "Suggest"))).clicked() {
                            *rename_input = conflict.suggested_name.clone();
                            *error = None;
                        }
                        ui.add_space(8.0);
                        if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "返回", "Back"))).clicked() {
                            *rename_mode = false;
                            *error = None;
                        }
                    });

                    if submit_rename {
                        match validate_entry_name(rename_input) {
                            Ok(valid) => {
                                surrender_current_focus(ctx);
                                action = DialogAction::ResolveConflict {
                                    task_id: *task_id,
                                    resolution: ConflictResolution::Rename(valid.to_string()),
                                };
                            }
                            Err(msg) => *error = Some(msg),
                        }
                    }
                } else {
                    let mut chosen: Option<ConflictResolution> = None;
                    ctx.input_mut(|i| {
                        if i.consume_key(Modifiers::NONE, Key::O) {
                            chosen = Some(ConflictResolution::Overwrite);
                        } else if i.consume_key(Modifiers::NONE, Key::A) {
                            chosen = Some(ConflictResolution::OverwriteAll);
                        } else if i.consume_key(Modifiers::NONE, Key::S) {
                            chosen = Some(ConflictResolution::Skip);
                        } else if i.consume_key(Modifiers::NONE, Key::K) {
                            chosen = Some(ConflictResolution::SkipAll);
                        } else if i.consume_key(Modifiers::NONE, Key::R) {
                            *rename_mode = true;
                            *just_opened = true;
                        }
                    });

                    modal_button_row(ui, |ui| {
                        if ui.add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "覆盖 (O)", "Overwrite (O)"))).clicked() {
                            chosen = Some(ConflictResolution::Overwrite);
                        }
                        ui.add_space(8.0);
                        if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "全部覆盖 (A)", "Overwrite All (A)"))).clicked() {
                            chosen = Some(ConflictResolution::OverwriteAll);
                        }
                        ui.add_space(8.0);
                        if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "跳过 (S)", "Skip (S)"))).clicked() {
                            chosen = Some(ConflictResolution::Skip);
                        }
                        ui.add_space(8.0);
                        if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "全部跳过 (K)", "Skip All (K)"))).clicked() {
                            chosen = Some(ConflictResolution::SkipAll);
                        }
                        ui.add_space(8.0);
                        if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "重命名 (R)", "Rename (R)"))).clicked() {
                            *rename_mode = true;
                            *just_opened = true;
                        }
                        ui.add_space(8.0);
                        if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消任务 (Esc)", "Cancel Task (Esc)"))).clicked() {
                            chosen = Some(ConflictResolution::CancelTask);
                        }
                    });

                    if let Some(resolution) = chosen {
                        surrender_current_focus(ctx);
                        action = DialogAction::ResolveConflict {
                            task_id: *task_id,
                            resolution,
                        };
                    }
                }
            }
            ActiveModal::MultiRename {
                pane,
                tab_id,
                parent_dir,
                targets,
                existing_siblings,
                options,
                plan,
                just_opened,
            } => {
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::Pencil,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        modal_title(ui, &style, crate::ui::i18n::t(ctx, "批量重命名", "Multi-Rename"));
                    });
                });
                ui.add_space(12.0);
                let mut changed = false;

                crate::ui::centered_row(ui, 28.0, |ui| {
                    ui.label(crate::ui::i18n::t(ctx, "匹配模式 (正则):", "Pattern (Regex):"));
                    let pat_resp = ui.add(
                        crate::ui::centered_singleline(&mut options.pattern)
                            .desired_width(ui.available_width())
                            .hint_text(crate::ui::i18n::t(
                                ctx,
                                r"例如 photo_(\d+)",
                                r"e.g. photo_(\d+)",
                            )),
                    );
                    if *just_opened {
                        pat_resp.request_focus();
                        *just_opened = false;
                    }
                    if pat_resp.changed() {
                        changed = true;
                    }
                });

                crate::ui::centered_row(ui, 28.0, |ui| {
                    ui.label(crate::ui::i18n::t(ctx, "替换为:", "Replace:"));
                    let rep_resp = ui.add(
                        crate::ui::centered_singleline(&mut options.replacement)
                            .desired_width(ui.available_width())
                            .hint_text(crate::ui::i18n::t(
                                ctx,
                                r"例如 img_$1",
                                r"e.g. img_$1",
                            )),
                    );
                    if rep_resp.changed() {
                        changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    if ui
                        .checkbox(&mut options.case_insensitive, crate::ui::i18n::t(ctx, "忽略大小写", "Case insensitive"))
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut options.replace_all, crate::ui::i18n::t(ctx, "全部替换", "Replace all"))
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut options.stem_only, crate::ui::i18n::t(ctx, "仅修改主文件名 (保留扩展名)", "Stem only (keep extension)"))
                        .changed()
                    {
                        changed = true;
                    }
                });

                if changed {
                    *plan = build_rename_plan(targets, existing_siblings, options);
                }

                if let Some(ref err) = plan.regex_error {
                    let msg = match crate::ui::i18n::current_language(ctx) {
                        crate::state::persist::Language::ZhCn => {
                            format!("正则表达式错误: {err}")
                        }
                        crate::state::persist::Language::EnUs => {
                            format!("Regex error: {err}")
                        }
                    };
                    ui.colored_label(Color32::from_rgb(220, 90, 90), msg);
                } else {
                    let valid_count = plan
                        .rows
                        .iter()
                        .filter(|r| r.status == RenameItemStatus::Valid)
                        .count();
                    let error_count = plan
                        .rows
                        .iter()
                        .filter(|r| {
                            !matches!(
                                r.status,
                                RenameItemStatus::Valid | RenameItemStatus::Unchanged
                            )
                        })
                        .count();
                    if error_count > 0 {
                        let msg = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("{valid_count} 项就绪，{error_count} 项存在错误或冲突")
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("{valid_count} ready, {error_count} with errors or conflicts")
                            }
                        };
                        ui.colored_label(Color32::from_rgb(220, 90, 90), msg);
                    } else {
                        let total = plan.rows.len();
                        let msg = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("共 {total} 项，将重命名 {valid_count} 项")
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("{total} total, {valid_count} to rename")
                            }
                        };
                        ui.weak(msg);
                    }
                }

                ui.separator();

                let table_height = (ui.available_height() - 36.0).max(120.0);
                ui.allocate_ui_with_layout(
                    egui::Vec2::new(ui.available_width(), table_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui_extras::TableBuilder::new(ui)
                            .id_salt("multi_rename_preview")
                            .striped(true)
                            .resizable(true)
                            .column(egui_extras::Column::initial(200.0).at_least(100.0))
                            .column(egui_extras::Column::initial(200.0).at_least(100.0))
                            .column(egui_extras::Column::remainder().at_least(120.0))
                            .header(20.0, |mut header| {
                                header.col(|ui| {
                                    ui.strong(crate::ui::i18n::t(ctx, "原名称", "Old Name"));
                                });
                                header.col(|ui| {
                                    ui.strong(crate::ui::i18n::t(ctx, "新名称", "New Name"));
                                });
                                header.col(|ui| {
                                    ui.strong(crate::ui::i18n::t(ctx, "状态", "Status"));
                                });
                            })
                            .body(|body| {
                                body.rows(20.0, plan.rows.len(), |mut row| {
                                    let Some(item) = plan.rows.get(row.index()) else {
                                        return;
                                    };
                                    let lang = crate::ui::i18n::current_language(ctx);
                                    let (status_text, color) = match &item.status {
                                        RenameItemStatus::Unchanged => (
                                            crate::ui::i18n::tr(lang, "未变更", "Unchanged")
                                                .to_string(),
                                            Color32::GRAY,
                                        ),
                                        RenameItemStatus::Valid => (
                                            crate::ui::i18n::tr(lang, "就绪", "Ready").to_string(),
                                            Color32::from_rgb(100, 200, 120),
                                        ),
                                        RenameItemStatus::EmptyName => (
                                            crate::ui::i18n::tr(lang, "名称为空", "Empty name")
                                                .to_string(),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::InvalidPath(e) => (
                                            match lang {
                                                crate::state::persist::Language::ZhCn => {
                                                    format!("无效: {e}")
                                                }
                                                crate::state::persist::Language::EnUs => {
                                                    format!("Invalid: {e}")
                                                }
                                            },
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::InvalidRegex(_) => (
                                            crate::ui::i18n::tr(
                                                lang,
                                                "正则无效",
                                                "Invalid regex",
                                            )
                                            .to_string(),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::ConflictExisting => (
                                            crate::ui::i18n::tr(
                                                lang,
                                                "与现有文件冲突",
                                                "Conflicts with existing file",
                                            )
                                            .to_string(),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::ConflictDuplicate => (
                                            crate::ui::i18n::tr(
                                                lang,
                                                "目标名称重复",
                                                "Duplicate target name",
                                            )
                                            .to_string(),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                    };

                                    row.col(|ui| {
                                        ui.add(egui::Label::new(&item.old_name).truncate());
                                    });
                                    row.col(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&item.new_name).color(color),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    row.col(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(status_text).color(color),
                                            )
                                            .truncate(),
                                        );
                                    });
                                });
                            });
                    },
                );

                ui.add_space(14.0);
                let mut cancel = false;
                let mut execute = false;
                modal_button_row(ui, |ui| {
                    if ui
                        .add_enabled(
                            plan.can_execute(),
                            modal_primary_button(&style, crate::ui::i18n::t(ctx, "执行重命名", "Apply Rename")),
                        )
                        .clicked()
                    {
                        execute = true;
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消 (Esc)", "Cancel (Esc)"))).clicked() {
                        cancel = true;
                    }
                });

                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if execute && plan.can_execute() {
                    surrender_current_focus(ctx);
                    action = DialogAction::SubmitBatchRename {
                        pane: *pane,
                        tab_id: *tab_id,
                        parent_dir: parent_dir.clone(),
                        plan: plan.clone(),
                    };
                }
            }
            ActiveModal::ShortcutsHelp => {
                let is_dark = ctx.global_style().visuals.dark_mode;
                let (border_color, header_fill) = modal_table_colors(is_dark);

                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::Keyboard,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        modal_title(ui, &style, crate::ui::i18n::t(ctx, "快捷键速查", "Keyboard Shortcuts"));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if modal_close_x_button(ui, &style).clicked() || enter_pressed {
                            action = DialogAction::Cancel;
                        }
                    });
                });
                ui.add_space(14.0);
                egui::ScrollArea::vertical()
                    .id_salt("shortcuts_help_scroll")
                    .max_height(380.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let table_w = (ui.available_width() - 12.0).max(260.0);
                        let is_en = crate::ui::i18n::current_language(ctx)
                            == crate::state::persist::Language::EnUs;
                        let groups: [(&str, &[(&str, &str)]); 3] = if is_en {
                            [
                                (
                                    "Navigation & Dual Panes",
                                    &[
                                        ("Tab", "Switch active pane (Left / Right)"),
                                        ("Up / Down / PgUp / PgDn / Home / End", "Move cursor"),
                                        ("Enter", "Open folder / archive / file"),
                                        ("Backspace", "Go to parent folder / exit archive"),
                                        ("Cmd/Ctrl + L", "Focus path bar"),
                                        ("Cmd/Ctrl + R", "Refresh active folder"),
                                    ][..],
                                ),
                                (
                                    "Selection & Tabs",
                                    &[
                                        ("Space / Insert", "Toggle selection and move down"),
                                        ("Cmd/Ctrl + A", "Select all visible items"),
                                        ("Cmd/Ctrl + T / W", "New / close tab"),
                                        ("Cmd/Ctrl + Tab", "Next / previous tab"),
                                        ("Cmd/Ctrl + G or /", "Quick filter current folder"),
                                    ][..],
                                ),
                                (
                                    "File Operations & Tools",
                                    &[
                                        ("F3 / Ctrl+Q", "Toggle right preview panel"),
                                        ("F4", "Open with system default app"),
                                        ("F5 / F6", "Copy (or extract) / move to opposite pane"),
                                        ("F7", "New folder"),
                                        ("Shift + F4", "New blank file"),
                                        ("F2 / Shift+F6", "Rename item"),
                                        ("Cmd/Ctrl + M", "Multi-rename tool (Regex)"),
                                        ("Cmd/Ctrl + C / X / V", "Copy / cut / paste files"),
                                        ("Alt + F5", "Compress to .zip / .tar.gz"),
                                        ("Alt + Enter", "Properties / recursive folder size"),
                                        ("Alt + ← / →", "History back / forward"),
                                        ("Cmd/Ctrl + D", "Quick jump favorites"),
                                        ("F9", "Open terminal in active folder"),
                                        ("F8 / Delete", "Move to OS Trash / Recycle Bin"),
                                        ("Shift + Delete", "Permanent delete (confirm)"),
                                        ("Cmd/Ctrl + F", "Recursive global search"),
                                    ][..],
                                ),
                            ]
                        } else {
                            [
                                (
                                    "导航与双栏",
                                    &[
                                        ("Tab", "切换活动面板（左 / 右）"),
                                        ("Up / Down / PgUp / PgDn / Home / End", "移动光标"),
                                        ("Enter", "打开目录 / 归档 / 文件"),
                                        ("Backspace", "返回上级目录 / 退出归档"),
                                        ("Cmd/Ctrl + L", "编辑路径栏"),
                                        ("Cmd/Ctrl + R", "刷新当前目录"),
                                    ][..],
                                ),
                                (
                                    "选择与标签页",
                                    &[
                                        ("Space / Insert", "切换选中并下移"),
                                        ("Cmd/Ctrl + A", "全选当前可见项目"),
                                        ("Cmd/Ctrl + T / W", "新建 / 关闭标签页"),
                                        ("Cmd/Ctrl + Tab", "下一个 / 上一个标签页"),
                                        ("Cmd/Ctrl + G 或 /", "当前目录快速过滤"),
                                    ][..],
                                ),
                                (
                                    "文件操作与工具",
                                    &[
                                        ("F3 / Ctrl+Q", "切换右侧快速预览"),
                                        ("F4", "使用系统默认程序打开"),
                                        ("F5 / F6", "复制（或提取）/ 移动到对侧面板"),
                                        ("F7", "新建文件夹"),
                                        ("Shift + F4", "新建空白文件"),
                                        ("F2 / Shift+F6", "重命名项目"),
                                        ("Cmd/Ctrl + M", "批量重命名工具（正则）"),
                                        ("Cmd/Ctrl + C / X / V", "复制 / 剪切 / 粘贴文件"),
                                        ("Alt + F5", "打包压缩为 .zip / .tar.gz"),
                                        ("Alt + Enter", "查看属性 / 递归统计文件夹大小"),
                                        ("Alt + ← / →", "目录历史后退 / 前进"),
                                        ("Cmd/Ctrl + D", "常用目录快速跳转"),
                                        ("F9", "在当前目录打开系统终端"),
                                        ("F8 / Delete", "移入系统废纸篓 / 回收站"),
                                        ("Shift + Delete", "永久删除（二次确认）"),
                                        ("Cmd/Ctrl + F", "全局递归查找面板"),
                                    ][..],
                                ),
                            ]
                        };
                        let table_headers = (
                            crate::ui::i18n::t(ctx, "快捷键", "Shortcut"),
                            crate::ui::i18n::t(ctx, "功能说明", "Description"),
                        );
                        for (idx, (group, bindings)) in groups.into_iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(12.0);
                            }
                            modal_section_title(ui, &style, group);
                            ui.add_space(6.0);
                            render_bordered_two_col_table(
                                ui,
                                table_w,
                                248.0,
                                26.0,
                                table_headers,
                                bindings,
                                border_color,
                                header_fill,
                                &style,
                                true,
                            );
                        }
                    });
            }
            ActiveModal::About => {
                let is_dark = ctx.global_style().visuals.dark_mode;
                let (border_color, header_fill) = modal_table_colors(is_dark);

                ui.horizontal(|ui| {
                    if let Some(tex) = about_icon_texture(ctx) {
                        ui.add(
                            egui::Image::new((tex.id(), egui::vec2(68.0, 68.0)))
                                .corner_radius(14.0),
                        );
                        ui.add_space(14.0);
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Luna Commander")
                                .size(18.0)
                                .strong()
                                .color(style.title_color),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            egui::RichText::new(match crate::ui::i18n::current_language(ctx) {
                                crate::state::persist::Language::ZhCn => {
                                    format!("版本 v{}  ·  Rust 2024 Edition", env!("CARGO_PKG_VERSION"))
                                }
                                crate::state::persist::Language::EnUs => {
                                    format!("Version v{}  ·  Rust 2024 Edition", env!("CARGO_PKG_VERSION"))
                                }
                            })
                            .size(12.5)
                            .color(style.description_color),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(crate::ui::i18n::t(ctx, "跨平台双栏文件管理器（macOS / Windows / Linux）", "Cross-platform dual-pane file manager (macOS / Windows / Linux)"))
                                .size(12.5)
                                .color(style.description_color),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if modal_close_x_button(ui, &style).clicked() || enter_pressed {
                            action = DialogAction::Cancel;
                        }
                    });
                });

                ui.add_space(14.0);
                modal_section_title(ui, &style, crate::ui::i18n::t(ctx, "技术栈", "Tech Stack"));
                ui.add_space(6.0);

                let is_en = crate::ui::i18n::current_language(ctx)
                    == crate::state::persist::Language::EnUs;
                let rows = if is_en {
                    [
                        ("Language & Build", "Rust 1.101 (2024 Edition) · Cargo"),
                        ("UI & Rendering", "egui 0.38 · eframe 0.38 · egui_extras 0.38"),
                        ("Icons & Fonts", "lucide-icons 1.96 · Sarasa SC (Ui / Gothic)"),
                        ("Async I/O", "crossbeam-channel 0.5 (background I/O workers)"),
                        ("OS & Watch", "notify 8.2 · trash 5.4 · directories 6"),
                        ("Media & Docs", "image 0.25 · kamadak-exif 0.6 · lofty 0.26 · egui_commonmark 0.27 · PDF"),
                        ("Archives", "zip 9.9 · flate2 1.1 · tar 0.4 · 7z (bsdtar)"),
                        ("Persistence", "serde 1.0 · serde_json 1.0"),
                    ]
                } else {
                    [
                        ("语言与构建", "Rust 1.101 (2024 Edition) · Cargo"),
                        ("UI 与渲染", "egui 0.38 · eframe 0.38 · egui_extras 0.38"),
                        ("图标与字体", "lucide-icons 1.96 · Sarasa SC (Ui / Gothic)"),
                        ("异步通信", "crossbeam-channel 0.5（后台 I/O 线程解耦）"),
                        ("系统与监听", "notify 8.2 · trash 5.4 · directories 6"),
                        ("媒体与文档", "image 0.25 · kamadak-exif 0.6 · lofty 0.26 · egui_commonmark 0.27 · PDF"),
                        ("归档处理", "zip 9.9 · flate2 1.1 · tar 0.4 · 7z (bsdtar)"),
                        ("状态持久化", "serde 1.0 · serde_json 1.0"),
                    ]
                };
                render_bordered_two_col_table(
                    ui,
                    ui.available_width(),
                    112.0,
                    26.0,
                    (
                        crate::ui::i18n::t(ctx, "模块", "Module"),
                        crate::ui::i18n::t(ctx, "技术实现", "Implementation"),
                    ),
                    &rows,
                    border_color,
                    header_fill,
                    &style,
                    false,
                );

                ui.add_space(14.0);

                ui.horizontal(|ui| {
                    modal_section_title(ui, &style, crate::ui::i18n::t(ctx, "在线更新 (GitHub Releases)", "Updates (GitHub Releases)"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let releases_url =
                            format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases");
                        if ui
                            .link(egui::RichText::new(crate::ui::i18n::t(ctx, "打开发布页", "Releases")).size(12.5))
                            .clicked()
                        {
                            action = DialogAction::OpenUrl(releases_url);
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(crate::ui::i18n::t(ctx, "镜像前缀 (可选):", "Mirror Prefix (Optional):"))
                            .size(12.5)
                            .color(style.description_color),
                    );
                    let mirror_resp = ui.add_sized(
                        [250.0, 26.0],
                        crate::ui::centered_singleline(update_mirror_input)
                            .hint_text(crate::ui::i18n::t(
                                ctx,
                                "例如 https://ghfast.top/",
                                "e.g. https://ghfast.top/",
                            )),
                    );
                    if mirror_resp.changed() && matches!(action, DialogAction::None) {
                        action = DialogAction::MirrorInputChanged;
                    }
                    let is_busy = matches!(
                        update_status,
                        UpdateStatus::Checking
                            | UpdateStatus::Downloading { .. }
                            | UpdateStatus::Extracting { .. }
                    );
                    if ui
                        .add_enabled(!is_busy, modal_primary_button(&style, crate::ui::i18n::t(ctx, "检查更新", "Check for Updates")))
                        .clicked()
                    {
                        action = DialogAction::CheckForUpdates;
                    }
                });
                ui.add_space(6.0);
                match update_status {
                    UpdateStatus::Idle => {
                        ui.label(
                            egui::RichText::new(crate::ui::i18n::t(
                                ctx,
                                "支持自动读取环境变量代理（HTTPS_PROXY / HTTP_PROXY）及可选镜像加速（自动记住）。",
                                "Supports HTTPS_PROXY / HTTP_PROXY environment variables and an optional mirror prefix (saved automatically).",
                            ))
                            .size(12.0)
                            .color(style.description_color),
                        );
                    }
                    UpdateStatus::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(crate::ui::i18n::t(
                                    ctx,
                                    "正在连接 GitHub 检查最新版本...",
                                    "Connecting to GitHub to check for updates...",
                                ))
                                .size(12.5)
                                .color(style.description_color),
                            );
                        });
                    }
                    UpdateStatus::UpToDate { checked_version } => {
                        let msg = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("当前已是最新版本（v{checked_version}）。")
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("You are up to date (v{checked_version}).")
                            }
                        };
                        ui.colored_label(Color32::from_rgb(46, 160, 67), msg);
                    }
                    UpdateStatus::Available(info) => {
                        let msg = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("发现新版本：{} (v{})", info.tag_name, info.version)
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("Update available: {} (v{})", info.tag_name, info.version)
                            }
                        };
                        ui.colored_label(Color32::from_rgb(46, 160, 67), msg);
                        if !info.notes.trim().is_empty() {
                            let preview: String =
                                info.notes.trim().lines().take(3).collect::<Vec<_>>().join("\n");
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(preview)
                                    .size(12.0)
                                    .color(style.description_color),
                            );
                        }
                        if matches!(install_target, InstallTarget::Translocated(_)) {
                            ui.add_space(4.0);
                            ui.colored_label(
                                Color32::from_rgb(230, 180, 75),
                                crate::ui::i18n::t(
                                    ctx,
                                    "提示：当前处于 macOS 临时隔离沙箱 (App Translocation)，请先在 Finder 中将 Luna Commander.app 移入 /Applications 文件夹后再启用自动替换更新。",
                                    "Note: Running under macOS App Translocation. Move Luna Commander.app to /Applications in Finder to enable automatic in-place updates.",
                                ),
                            );
                        }
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            if let Some(asset) = &info.asset {
                                let size_text = if asset.size > 0 {
                                    format!(" ({})", format_bytes(asset.size))
                                } else {
                                    String::new()
                                };
                                let is_zip = asset.name.to_ascii_lowercase().ends_with(".zip");
                                if is_zip && install_target.can_install_interactively() {
                                    let install_btn_label = match crate::ui::i18n::current_language(ctx) {
                                        crate::state::persist::Language::ZhCn => {
                                            format!("立即更新并重启{size_text}")
                                        }
                                        crate::state::persist::Language::EnUs => {
                                            format!("Update & Restart{size_text}")
                                        }
                                    };
                                    if ui
                                        .add(modal_primary_button(&style, &install_btn_label))
                                        .clicked()
                                    {
                                        action = DialogAction::StageAndInstallUpdate {
                                            version: info.version.clone(),
                                            url: asset.download_url.clone(),
                                            file_name: asset.name.clone(),
                                            restart_immediately: true,
                                        };
                                    }
                                    if ui
                                        .add(modal_secondary_button(
                                            &style,
                                            if install_target.can_install_silently_on_exit() {
                                                crate::ui::i18n::t(
                                                    ctx,
                                                    "后台暂存（退出自动更新）",
                                                    "Stage (Update on Exit)",
                                                )
                                            } else {
                                                crate::ui::i18n::t(
                                                    ctx,
                                                    "仅下载并准备更新",
                                                    "Download & Prepare Only",
                                                )
                                            },
                                        ))
                                        .clicked()
                                    {
                                        action = DialogAction::StageAndInstallUpdate {
                                            version: info.version.clone(),
                                            url: asset.download_url.clone(),
                                            file_name: asset.name.clone(),
                                            restart_immediately: false,
                                        };
                                    }
                                } else {
                                    let dl_btn_label = match crate::ui::i18n::current_language(ctx) {
                                        crate::state::persist::Language::ZhCn => {
                                            format!("下载安装包{size_text}")
                                        }
                                        crate::state::persist::Language::EnUs => {
                                            format!("Download Package{size_text}")
                                        }
                                    };
                                    if ui
                                        .add(modal_primary_button(&style, &dl_btn_label))
                                        .clicked()
                                    {
                                        action = DialogAction::DownloadUpdate {
                                            url: asset.download_url.clone(),
                                            file_name: asset.name.clone(),
                                        };
                                    }
                                }
                            } else {
                                ui.label(
                                    egui::RichText::new(crate::ui::i18n::t(
                                        ctx,
                                        "未匹配到当前平台的预编译安装包，请前往发布页手动下载。",
                                        "No prebuilt package matched this platform. Please download manually from the release page.",
                                    ))
                                    .size(12.0)
                                    .color(style.description_color),
                                );
                            }
                            if ui
                                .add(modal_secondary_button(
                                    &style,
                                    crate::ui::i18n::t(ctx, "浏览器打开", "Open in Browser"),
                                ))
                                .clicked()
                            {
                                action = DialogAction::OpenUrl(info.html_url.clone());
                            }
                        });
                    }
                    UpdateStatus::Downloading { downloaded, total } => {
                        let frac = total
                            .filter(|&t| t > 0)
                            .map(|t| (*downloaded as f32 / t as f32).clamp(0.0, 1.0));
                        let label = match (crate::ui::i18n::current_language(ctx), total) {
                            (crate::state::persist::Language::ZhCn, Some(t)) if *t > 0 => format!(
                                "正在下载更新包：{} / {} ({:.0}%)",
                                format_bytes(*downloaded),
                                format_bytes(*t),
                                frac.unwrap_or(0.0) * 100.0
                            ),
                            (crate::state::persist::Language::EnUs, Some(t)) if *t > 0 => format!(
                                "Downloading update: {} / {} ({:.0}%)",
                                format_bytes(*downloaded),
                                format_bytes(*t),
                                frac.unwrap_or(0.0) * 100.0
                            ),
                            (crate::state::persist::Language::ZhCn, _) => {
                                format!("正在下载更新包：{}", format_bytes(*downloaded))
                            }
                            (crate::state::persist::Language::EnUs, _) => {
                                format!("Downloading update: {}", format_bytes(*downloaded))
                            }
                        };
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::ProgressBar::new(frac.unwrap_or(0.0))
                                    .desired_width(340.0)
                                    .text(label),
                            );
                            ui.add_space(8.0);
                            if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                                action = DialogAction::CancelUpdateDownload;
                            }
                        });
                    }
                    UpdateStatus::Extracting { version } => {
                        let msg = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("正在解压并校验更新包 v{version}...")
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("Extracting and verifying update v{version}...")
                            }
                        };
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(msg)
                                    .size(12.5)
                                    .color(style.description_color),
                            );
                        });
                    }
                    UpdateStatus::Downloaded(path) => {
                        let msg = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("安装包已保存至：{}", path.display())
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("Package saved to: {}", path.display())
                            }
                        };
                        ui.colored_label(Color32::from_rgb(46, 160, 67), msg);
                        ui.add_space(6.0);
                        if ui
                            .add(modal_primary_button(
                                &style,
                                crate::ui::i18n::t(
                                    ctx,
                                    "打开下载目录 / 安装包",
                                    "Reveal Download / Package",
                                ),
                            ))
                            .clicked()
                        {
                            action = DialogAction::RevealDownloadedUpdate(path.clone());
                        }
                    }
                    UpdateStatus::ReadyToInstall(prepared) => {
                        let hint = match (
                            crate::ui::i18n::current_language(ctx),
                            install_target.can_install_silently_on_exit(),
                        ) {
                            (crate::state::persist::Language::ZhCn, true) => format!(
                                "新版本 v{} 已解压校验就绪！可立即重启生效，或关闭软件时自动静默完成更新。",
                                prepared.version
                            ),
                            (crate::state::persist::Language::ZhCn, false) => format!(
                                "新版本 v{} 已解压校验就绪！点击下方按钮授权并重启完成更新。",
                                prepared.version
                            ),
                            (crate::state::persist::Language::EnUs, true) => format!(
                                "Version v{} is ready! Restart now to apply, or quit to update silently.",
                                prepared.version
                            ),
                            (crate::state::persist::Language::EnUs, false) => format!(
                                "Version v{} is ready! Click below to authorize and restart to finish updating.",
                                prepared.version
                            ),
                        };
                        ui.colored_label(Color32::from_rgb(46, 160, 67), hint);
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(modal_primary_button(
                                    &style,
                                    crate::ui::i18n::t(
                                        ctx,
                                        "立即重启完成更新",
                                        "Restart & Finish Update",
                                    ),
                                ))
                                .clicked()
                            {
                                action = DialogAction::RestartAndInstallUpdate(prepared.clone());
                            }
                            ui.add_space(8.0);
                            if ui
                                .add(modal_secondary_button(
                                    &style,
                                    crate::ui::i18n::t(
                                        ctx,
                                        "打开缓存包目录",
                                        "Open Cache Folder",
                                    ),
                                ))
                                .clicked()
                            {
                                action = DialogAction::RevealDownloadedUpdate(
                                    prepared.archive_path.clone(),
                                );
                            }
                        });
                    }
                    UpdateStatus::Error(err) => {
                        let msg = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("更新失败：{err}")
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("Update failed: {err}")
                            }
                        };
                        ui.colored_label(Color32::from_rgb(220, 75, 75), msg);
                        ui.label(
                            egui::RichText::new(crate::ui::i18n::t(
                                ctx,
                                "可尝试设置 HTTPS_PROXY 环境变量、填写镜像前缀，或点击右上角“打开发布页”手动下载。",
                                "Try setting HTTPS_PROXY, adding a mirror prefix, or clicking “Releases Page” above to download manually.",
                            ))
                            .size(12.0)
                            .color(style.description_color),
                        );
                    }
                }
            }
            ActiveModal::PreviewSettings {
                draft,
                ffmpeg_status,
            } => {
                let mut close_clicked = false;
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::SlidersHorizontal,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        modal_title(ui, &style, crate::ui::i18n::t(ctx, "预览与媒体模块设置", "Preview & Media Settings"));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if modal_close_x_button(ui, &style).clicked() {
                            close_clicked = true;
                        }
                    });
                });

                ui.add_space(12.0);
                let mut recheck_ffmpeg = false;
                let modal_inner_w = ui.available_width();
                let tab_state_id = egui::Id::unique("preview_settings_active_tab");
                let mut active_tab: usize =
                    ctx.data(|d| d.get_temp::<usize>(tab_state_id)).unwrap_or(0);
                if active_tab >= 6 {
                    active_tab = 0;
                }

                let nav_w = 140.0;
                let body_h = 232.0;
                let divider_gap = 12.0;
                let content_w = (modal_inner_w - nav_w - divider_gap - 1.0).max(320.0);

                ui.allocate_ui_with_layout(
                    egui::vec2(modal_inner_w, body_h),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                        // Left navigation tabs
                        ui.allocate_ui_with_layout(
                            egui::vec2(nav_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                let tabs: [(usize, Icon, &str, bool); 6] = [
                                    (0, Icon::FileImage, crate::ui::i18n::t(ctx, "图片与 EXIF", "Image & EXIF"), draft.image_enabled),
                                    (1, Icon::FileText, "Markdown", draft.markdown_enabled),
                                    (2, Icon::Music, crate::ui::i18n::t(ctx, "音频与封面", "Audio & Cover"), draft.audio_enabled),
                                    (3, Icon::Film, crate::ui::i18n::t(ctx, "视频预览", "Video"), draft.video_enabled),
                                    (4, Icon::BookOpen, crate::ui::i18n::t(ctx, "PDF 预览", "PDF"), draft.pdf_enabled),
                                    (5, Icon::FileArchive, crate::ui::i18n::t(ctx, "压缩文件", "Archive"), draft.archive_enabled),
                                ];
                                for (idx, icon, label, enabled) in tabs {
                                    let selected = active_tab == idx;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(nav_w, 34.0),
                                        egui::Sense::click(),
                                    );
                                    if ui.is_rect_visible(rect) {
                                        let (bg, stroke, fg) = if selected {
                                            (
                                                style.primary_fill.gamma_multiply(0.18),
                                                egui::Stroke::new(1.0, style.primary_fill),
                                                style.primary_fill,
                                            )
                                        } else if resp.hovered() {
                                            (
                                                style.secondary_fill,
                                                egui::Stroke::new(1.0, style.card_stroke.color),
                                                style.title_color,
                                            )
                                        } else {
                                            (
                                                Color32::TRANSPARENT,
                                                egui::Stroke::new(1.0, Color32::TRANSPARENT),
                                                style.description_color,
                                            )
                                        };
                                        ui.painter().rect(
                                            rect,
                                            egui::CornerRadius::same(6),
                                            bg,
                                            stroke,
                                            egui::StrokeKind::Inside,
                                        );
                                        let icon_galley = ui.painter().layout_no_wrap(
                                            icon.unicode().to_string(),
                                            egui::FontId::new(14.0, lucide_family()),
                                            fg,
                                        );
                                        let icon_center_y = if icon_galley.mesh_bounds.is_positive()
                                        {
                                            icon_galley.mesh_bounds.center().y
                                        } else {
                                            icon_galley.size().y * 0.5
                                        };
                                        ui.painter().galley(
                                            egui::pos2(
                                                rect.left() + 10.0,
                                                rect.center().y - icon_center_y,
                                            ),
                                            icon_galley,
                                            fg,
                                        );
                                        let text_fg = if selected { style.title_color } else { fg };
                                        let text_galley = ui.painter().layout_no_wrap(
                                            label.to_string(),
                                            egui::FontId::proportional(13.0),
                                            text_fg,
                                        );
                                        let text_center_y = crate::ui::icons::text_optical_center_y(
                                            ui,
                                            egui::FontId::proportional(13.0),
                                            label,
                                        );
                                        ui.painter().galley(
                                            egui::pos2(
                                                rect.left() + 31.0,
                                                rect.center().y - text_center_y,
                                            ),
                                            text_galley,
                                            text_fg,
                                        );
                                        // Subtle status dot indicating whether the module is enabled.
                                        let dot_color = if enabled {
                                            Color32::from_rgb(46, 160, 67)
                                        } else {
                                            style.description_color.gamma_multiply(0.45)
                                        };
                                        ui.painter().circle_filled(
                                            egui::pos2(rect.right() - 10.0, rect.center().y),
                                            3.0,
                                            dot_color,
                                        );
                                    }
                                    if resp.hovered() {
                                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if resp.clicked() {
                                        active_tab = idx;
                                        ctx.data_mut(|d| d.insert_temp(tab_state_id, active_tab));
                                    }
                                }
                            },
                        );

                        ui.add_space(divider_gap * 0.5);
                        let (sep_rect, _) = ui.allocate_exact_size(
                            egui::vec2(1.0, body_h),
                            egui::Sense::hover(),
                        );
                        if ui.is_rect_visible(sep_rect) {
                            ui.painter().vline(
                                sep_rect.center().x,
                                sep_rect.y_range(),
                                style.card_stroke,
                            );
                        }
                        ui.add_space(divider_gap * 0.5);

                        // Right content panel for active tab
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_width(content_w);
                                ui.set_max_width(content_w);
                                ui.spacing_mut().button_padding = egui::vec2(9.0, 3.5);
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);

                                match active_tab {
                                    0 => {
                                        ui.checkbox(
                                            &mut draft.image_enabled,
                                            crate::ui::i18n::t(ctx, "启用图片预览", "Enable Image Preview"),
                                        );
                                        ui.add_space(2.0);
                                        ui.add_enabled_ui(draft.image_enabled, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.checkbox(
                                                    &mut draft.image_show_exif,
                                                    crate::ui::i18n::t(ctx, "显示 EXIF 信息", "Show EXIF"),
                                                );
                                                ui.add_space(8.0);
                                                ui.checkbox(
                                                    &mut draft.image_exif_auto_orient,
                                                    crate::ui::i18n::t(ctx, "EXIF 自动旋转", "Auto-orient EXIF"),
                                                );
                                            });
                                            ui.checkbox(
                                                &mut draft.image_auto_play_anim,
                                                crate::ui::i18n::t(ctx, "自动播放动图 (GIF / WebP)", "Auto-play GIF / WebP"),
                                            );
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(crate::ui::i18n::t(ctx, "最大边长", "Max size"));
                                                for dim in [1024u32, 2048, 4096] {
                                                    if settings_option_pill(
                                                        ui,
                                                        &style,
                                                        draft.image_max_dimension == dim,
                                                        &format!("{dim} px"),
                                                    )
                                                    .clicked()
                                                    {
                                                        draft.image_max_dimension = dim;
                                                    }
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label(crate::ui::i18n::t(ctx, "文件上限", "Size limit"));
                                                ui.add(
                                                    egui::DragValue::new(&mut draft.image_max_mb)
                                                        .range(2..=100)
                                                        .suffix(" MB"),
                                                );
                                            });
                                        });
                                    }
                                    1 => {
                                        ui.checkbox(
                                            &mut draft.markdown_enabled,
                                            crate::ui::i18n::t(ctx, "启用 Markdown 渲染", "Enable Markdown Rendering"),
                                        );
                                        ui.add_space(2.0);
                                        ui.add_enabled_ui(draft.markdown_enabled, |ui| {
                                            ui.checkbox(
                                                &mut draft.markdown_default_rendered,
                                                crate::ui::i18n::t(ctx, "默认渲染视图", "Default rendered view"),
                                            );
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.label(crate::ui::i18n::t(ctx, "读取上限", "Read limit"));
                                            for kb in [128u32, 256, 512, 1024] {
                                                if settings_option_pill(
                                                    ui,
                                                    &style,
                                                    draft.text_max_kb == kb,
                                                    &format!("{kb} KB"),
                                                )
                                                .clicked()
                                                {
                                                    draft.text_max_kb = kb;
                                                }
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label(crate::ui::i18n::t(ctx, "最大行数", "Max lines"));
                                            ui.add(
                                                egui::DragValue::new(&mut draft.text_max_lines)
                                                    .range(200..=10_000)
                                                    .speed(50),
                                            );
                                        });
                                    }
                                    2 => {
                                        ui.checkbox(
                                            &mut draft.audio_enabled,
                                            crate::ui::i18n::t(ctx, "启用音频信息提取", "Enable Audio Metadata"),
                                        );
                                        ui.add_space(2.0);
                                        ui.add_enabled_ui(draft.audio_enabled, |ui| {
                                            ui.checkbox(
                                                &mut draft.audio_show_cover,
                                                crate::ui::i18n::t(ctx, "显示专辑封面", "Show cover art"),
                                            );
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(crate::ui::i18n::t(ctx, "封面尺寸", "Cover size"));
                                                for sz in [256u32, 512, 768] {
                                                    if settings_option_pill(
                                                        ui,
                                                        &style,
                                                        draft.audio_cover_max_dimension == sz,
                                                        &format!("{sz} px"),
                                                    )
                                                    .clicked()
                                                    {
                                                        draft.audio_cover_max_dimension = sz;
                                                    }
                                                }
                                            });
                                        });
                                    }
                                    3 => {
                                        ui.checkbox(
                                            &mut draft.video_enabled,
                                            crate::ui::i18n::t(ctx, "启用视频预览", "Enable Video Preview"),
                                        );
                                        ui.add_space(2.0);
                                        ui.add_enabled_ui(draft.video_enabled, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.checkbox(
                                                    &mut draft.video_extract_poster,
                                                    crate::ui::i18n::t(ctx, "首帧缩略图", "Poster frame"),
                                                );
                                                ui.add_space(8.0);
                                                ui.checkbox(
                                                    &mut draft.video_auto_play,
                                                    crate::ui::i18n::t(ctx, "自动静音播放", "Auto-play muted"),
                                                );
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(crate::ui::i18n::t(ctx, "画面上限", "Max width"));
                                                for dim in [480u32, 640, 960, 1280] {
                                                    if settings_option_pill(
                                                        ui,
                                                        &style,
                                                        draft.video_max_dimension == dim,
                                                        &format!("{dim} px"),
                                                    )
                                                    .clicked()
                                                    {
                                                        draft.video_max_dimension = dim;
                                                    }
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label(crate::ui::i18n::t(ctx, "预览帧率", "Frame rate"));
                                                for fps in [12u32, 15, 20, 24, 30] {
                                                    if settings_option_pill(
                                                        ui,
                                                        &style,
                                                        draft.video_target_fps == fps,
                                                        &format!("{fps}"),
                                                    )
                                                    .clicked()
                                                    {
                                                        draft.video_target_fps = fps;
                                                    }
                                                }
                                                ui.weak("fps");
                                            });
                                            crate::ui::centered_row(ui, 28.0, |ui| {
                                                ui.label("ffmpeg");
                                                let input_w = (content_w - 130.0).max(120.0);
                                                ui.add(
                                                    crate::ui::centered_singleline(
                                                        &mut draft.ffmpeg_custom_dir,
                                                    )
                                                    .desired_width(input_w)
                                                    .hint_text(crate::ui::i18n::t(
                                                        ctx,
                                                        "自动探测 PATH",
                                                        "Auto-detect from PATH",
                                                    )),
                                                );
                                                if ui.button(crate::ui::i18n::t(ctx, "检测", "Detect")).clicked() {
                                                    recheck_ffmpeg = true;
                                                }
                                            });
                                            ui.label(
                                                egui::RichText::new(ffmpeg_status.as_str())
                                                    .size(12.0)
                                                    .color(style.description_color),
                                            );
                                        });
                                    }
                                    4 => {
                                        ui.checkbox(&mut draft.pdf_enabled, crate::ui::i18n::t(ctx, "启用 PDF 预览", "Enable PDF Preview"));
                                        ui.add_space(4.0);
                                        ui.add_enabled_ui(draft.pdf_enabled, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(crate::ui::i18n::t(ctx, "渲染清晰度", "Resolution"));
                                                for dim in [1024u32, 1600, 2048] {
                                                    if settings_option_pill(
                                                        ui,
                                                        &style,
                                                        draft.pdf_max_dimension == dim,
                                                        &format!("{dim} px"),
                                                    )
                                                    .clicked()
                                                    {
                                                        draft.pdf_max_dimension = dim;
                                                    }
                                                }
                                            });
                                        });
                                    }
                                    5 => {
                                        ui.checkbox(
                                            &mut draft.archive_enabled,
                                            crate::ui::i18n::t(ctx, "启用压缩文件预览 (.zip / .tar.gz / .tgz / .7z)", "Enable Archive Preview (.zip / .tar.gz / .tgz / .7z)"),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(crate::ui::i18n::t(
                                                ctx,
                                                "预览面板内支持多级目录浏览、拖动解压及右键解压到对侧面板。\n7z 格式在 macOS/Windows 上通过系统自带 bsdtar / tar 调用，无额外依赖。",
                                                "Supports nested folder browsing, drag-to-extract, and context-menu extract to the opposite pane.\n7z archives use the system bsdtar / tar on macOS and Windows with no extra dependencies.",
                                            ))
                                            .size(12.0)
                                            .color(style.description_color),
                                        );
                                    }
                                    _ => {}
                                }
                            },
                        );
                    },
                );

                ui.add_space(14.0);
                let mut save_clicked = enter_pressed;
                let mut reset_defaults = false;
                modal_button_row(ui, |ui| {
                    if ui
                        .add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "保存", "Save")))
                        .clicked()
                    {
                        save_clicked = true;
                    }
                    ui.add_space(8.0);
                    if ui
                        .add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "重置默认", "Reset Defaults")))
                        .clicked()
                    {
                        reset_defaults = true;
                    }
                    ui.add_space(8.0);
                    if ui
                        .add(modal_secondary_button(
                            &style,
                            crate::ui::i18n::t(ctx, "取消", "Cancel"),
                        ))
                        .clicked()
                    {
                        close_clicked = true;
                    }
                });

                if reset_defaults {
                    *draft = PreviewSettings::default();
                    recheck_ffmpeg = true;
                }

                if close_clicked {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if save_clicked {
                    surrender_current_focus(ctx);
                    action = DialogAction::SavePreviewSettings(draft.clone().clamped());
                } else if recheck_ffmpeg {
                    action = DialogAction::RefreshFfmpegStatus(draft.ffmpeg_custom_dir.clone());
                }
            }
            ActiveModal::Hotlist {
                current_dir,
                entries,
                favorites,
                recent,
            } => {
                let mut close_clicked = false;
                let mut navigate_to: Option<PathBuf> = None;
                let mut add_fav: Option<PathBuf> = None;

                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::Bookmark,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        modal_title(ui, &style, crate::ui::i18n::t(ctx, "快速跳转", "Directory Hotlist"));
                        modal_desc(ui, &style, &current_dir.display().to_string());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if modal_close_x_button(ui, &style).clicked() {
                            close_clicked = true;
                        }
                    });
                });

                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .id_salt("hotlist_scroll")
                    .max_height(340.0)
                    .show(ui, |ui| {
                        if !favorites.is_empty() {
                            ui.label(egui::RichText::new(crate::ui::i18n::t(ctx, "个人收藏", "Favorites")).strong().size(12.0));
                            ui.add_space(4.0);
                            for (label, path) in favorites.iter() {
                                let text = format!("★  {label}    {}", path.display());
                                if ui
                                    .add(
                                        egui::Button::new(egui::RichText::new(text).size(12.5))
                                            .min_size(egui::vec2(ui.available_width(), 26.0))
                                            .frame(false),
                                    )
                                    .on_hover_text(path.to_string_lossy().as_ref())
                                    .clicked()
                                {
                                    navigate_to = Some(path.clone());
                                }
                            }
                            ui.add_space(8.0);
                        }

                        if !entries.is_empty() {
                            ui.label(egui::RichText::new(crate::ui::i18n::t(ctx, "快速访问", "Quick Access")).strong().size(12.0));
                            ui.add_space(4.0);
                            for (label, path) in entries.iter() {
                                let text = format!("{label}    {}", path.display());
                                if ui
                                    .add(
                                        egui::Button::new(egui::RichText::new(text).size(12.5))
                                            .min_size(egui::vec2(ui.available_width(), 26.0))
                                            .frame(false),
                                    )
                                    .on_hover_text(path.to_string_lossy().as_ref())
                                    .clicked()
                                {
                                    navigate_to = Some(path.clone());
                                }
                            }
                            ui.add_space(8.0);
                        }

                        if !recent.is_empty() {
                            ui.label(egui::RichText::new(crate::ui::i18n::t(ctx, "最近访问历史", "Recent History")).strong().size(12.0));
                            ui.add_space(4.0);
                            for path in recent.iter() {
                                let text = path.to_string_lossy().into_owned();
                                if ui
                                    .add(
                                        egui::Button::new(egui::RichText::new(&text).size(12.0))
                                            .min_size(egui::vec2(ui.available_width(), 24.0))
                                            .frame(false),
                                    )
                                    .on_hover_text(text.as_str())
                                    .clicked()
                                {
                                    navigate_to = Some(path.clone());
                                }
                            }
                        }
                    });

                ui.add_space(12.0);
                let already_fav = favorites.iter().any(|(_, p)| p == current_dir);
                modal_button_row(ui, |ui| {
                    if ui
                        .add_enabled(
                            !already_fav,
                            modal_primary_button(
                                &style,
                                if already_fav {
                                    crate::ui::i18n::t(ctx, "已收藏", "Pinned")
                                } else {
                                    crate::ui::i18n::t(ctx, "收藏当前目录", "Pin Current Dir")
                                },
                            ),
                        )
                        .clicked()
                    {
                        add_fav = Some(current_dir.clone());
                    }
                    ui.add_space(8.0);
                    if ui
                        .add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "关闭", "Close")))
                        .clicked()
                    {
                        close_clicked = true;
                    }
                });

                if let Some(p) = navigate_to {
                    surrender_current_focus(ctx);
                    action = DialogAction::HotlistNavigate(p);
                } else if let Some(p) = add_fav {
                    surrender_current_focus(ctx);
                    action = DialogAction::HotlistAddFavorite(p);
                } else if close_clicked {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                }
            }
            ActiveModal::Properties {
                path,
                properties,
                cancel_flag,
                ..
            } => {
                let mut close_clicked = enter_pressed;
                let mut copy_path = false;
                let title = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.to_string_lossy().into_owned());

                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::Info,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        let prop_title = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => format!("属性 — {title}"),
                            crate::state::persist::Language::EnUs => format!("Properties — {title}"),
                        };
                        modal_title(ui, &style, &prop_title);
                        modal_desc(ui, &style, &path.to_string_lossy());
                    });
                });

                ui.add_space(12.0);
                match properties {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(crate::ui::i18n::t(
                                ctx,
                                "正在后台统计大小与属性...",
                                "Calculating size and properties in background...",
                            ));
                        });
                    }
                    Some(Err(err)) => {
                        ui.colored_label(Color32::from_rgb(220, 100, 100), err.as_str());
                    }
                    Some(Ok(props)) => {
                        let lang = crate::ui::i18n::current_language(ctx);
                        let kind_label = if props.is_symlink {
                            crate::ui::i18n::tr(lang, "符号链接", "Symbolic Link")
                        } else if props.is_dir {
                            crate::ui::i18n::tr(lang, "文件夹", "Folder")
                        } else {
                            crate::ui::i18n::tr(lang, "文件", "File")
                        };
                        let size_text = match lang {
                            crate::state::persist::Language::ZhCn => format!(
                                "{} ({} 字节)",
                                format_bytes(props.total_bytes),
                                props.total_bytes
                            ),
                            crate::state::persist::Language::EnUs => format!(
                                "{} ({} bytes)",
                                format_bytes(props.total_bytes),
                                props.total_bytes
                            ),
                        };
                        egui::Grid::new("properties_grid")
                            .num_columns(2)
                            .spacing([16.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(crate::ui::i18n::tr(lang, "类型", "Type"))
                                        .color(style.description_color),
                                );
                                ui.label(kind_label);
                                ui.end_row();

                                ui.label(
                                    egui::RichText::new(crate::ui::i18n::tr(lang, "大小", "Size"))
                                        .color(style.description_color),
                                );
                                ui.label(egui::RichText::new(size_text).strong());
                                ui.end_row();

                                if props.is_dir {
                                    ui.label(
                                        egui::RichText::new(crate::ui::i18n::tr(
                                            lang,
                                            "包含内容",
                                            "Contains",
                                        ))
                                        .color(style.description_color),
                                    );
                                    let contains = match lang {
                                        crate::state::persist::Language::ZhCn => format!(
                                            "{} 个文件，{} 个子文件夹",
                                            props.file_count, props.dir_count
                                        ),
                                        crate::state::persist::Language::EnUs => format!(
                                            "{} files, {} folders",
                                            props.file_count, props.dir_count
                                        ),
                                    };
                                    ui.label(contains);
                                    ui.end_row();
                                }

                                ui.label(
                                    egui::RichText::new(crate::ui::i18n::tr(
                                        lang,
                                        "权限",
                                        "Permissions",
                                    ))
                                    .color(style.description_color),
                                );
                                ui.label(&props.permissions_text);
                                ui.end_row();

                                ui.label(
                                    egui::RichText::new(crate::ui::i18n::tr(
                                        lang,
                                        "修改时间",
                                        "Modified",
                                    ))
                                    .color(style.description_color),
                                );
                                ui.label(format_modified(props.modified));
                                ui.end_row();

                                ui.label(
                                    egui::RichText::new(crate::ui::i18n::tr(
                                        lang,
                                        "创建时间",
                                        "Created",
                                    ))
                                    .color(style.description_color),
                                );
                                ui.label(format_modified(props.created));
                                ui.end_row();

                                if let Some(target) = &props.symlink_target {
                                    ui.label(
                                        egui::RichText::new(crate::ui::i18n::tr(
                                            lang,
                                            "链接目标",
                                            "Link Target",
                                        ))
                                        .color(style.description_color),
                                    );
                                    ui.label(target.to_string_lossy().as_ref());
                                    ui.end_row();
                                }
                            });
                    }
                }

                ui.add_space(16.0);
                modal_button_row(ui, |ui| {
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "复制路径", "Copy Path"))).clicked() {
                        copy_path = true;
                    }
                    ui.add_space(8.0);
                    if ui
                        .add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "关闭", "Close")))
                        .clicked()
                    {
                        close_clicked = true;
                    }
                });

                if copy_path {
                    action = DialogAction::CopyTextToClipboard(path.to_string_lossy().into_owned());
                } else if close_clicked {
                    cancel_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                }
            }
            ActiveModal::CreateArchive {
                source_pane,
                source_tab_id,
                target_dir,
                sources,
                archive_name,
                format,
                error,
                just_opened,
            } => {
                let mut submit = enter_pressed;
                let mut cancel = false;

                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::FileArchive,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        let arch_title = match crate::ui::i18n::current_language(ctx) {
                            crate::state::persist::Language::ZhCn => {
                                format!("打包压缩 {} 项", sources.len())
                            }
                            crate::state::persist::Language::EnUs => {
                                format!("Compress {} items", sources.len())
                            }
                        };
                        modal_title(ui, &style, &arch_title);
                        modal_desc(ui, &style, &format!("→ {}", target_dir.display()));
                    });
                });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.label(crate::ui::i18n::t(ctx, "格式:", "Format:"));
                    for fmt in [ArchiveFormat::Zip, ArchiveFormat::TarGz] {
                        if settings_option_pill(ui, &style, *format == fmt, fmt.label()).clicked()
                            && *format != fmt
                        {
                            let stem = archive_name
                                .strip_suffix(".tar.gz")
                                .or_else(|| archive_name.strip_suffix(".tgz"))
                                .or_else(|| archive_name.strip_suffix(".zip"))
                                .unwrap_or(archive_name.as_str())
                                .to_string();
                            *format = fmt;
                            *archive_name = format!("{stem}{}", fmt.extension());
                            *error = None;
                        }
                    }
                });

                ui.add_space(8.0);
                let mut out = crate::ui::centered_singleline(archive_name)
                    .desired_width(ui.available_width())
                    .hint_text(crate::ui::i18n::t(ctx, "压缩包名称", "Archive name"))
                    .show(ui);
                if *just_opened {
                    out.response.request_focus();
                    let stem_len = archive_name
                        .strip_suffix(format.extension())
                        .unwrap_or(archive_name.as_str())
                        .chars()
                        .count();
                    out.state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(0),
                        CCursor::new(stem_len),
                    )));
                    out.state.store(ctx, out.response.id);
                    *just_opened = false;
                }
                if out.response.changed() {
                    *error = None;
                }

                if let Some(err) = error.as_deref() {
                    ui.add_space(6.0);
                    ui.colored_label(Color32::from_rgb(220, 100, 100), err);
                }

                ui.add_space(16.0);
                modal_button_row(ui, |ui| {
                    if ui
                        .add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "压缩", "Create")))
                        .clicked()
                    {
                        submit = true;
                    }
                    ui.add_space(8.0);
                    if ui
                        .add(modal_secondary_button(
                            &style,
                            crate::ui::i18n::t(ctx, "取消", "Cancel"),
                        ))
                        .clicked()
                    {
                        cancel = true;
                    }
                });

                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if submit {
                    let trimmed = archive_name.trim().to_string();
                    if let Err(msg) = validate_entry_name(&trimmed) {
                        *error = Some(msg);
                    } else {
                        let final_name = if trimmed
                            .to_ascii_lowercase()
                            .ends_with(format.extension())
                        {
                            trimmed
                        } else {
                            format!("{trimmed}{}", format.extension())
                        };
                        let output_path = target_dir.join(&final_name);
                        surrender_current_focus(ctx);
                        action = DialogAction::SubmitCreateArchive {
                            source_pane: *source_pane,
                            source_tab_id: *source_tab_id,
                            sources: sources.clone(),
                            output_path,
                            format: *format,
                        };
                    }
                }
            }
            ActiveModal::NewFile {
                pane,
                tab_id,
                parent_dir,
                input,
                error,
                just_opened,
            } => {
                let mut confirm = enter_pressed;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::FilePlus,
                        style.badge_accent_bg,
                        style.badge_accent_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(340.0);
                        modal_title(ui, &style, crate::ui::i18n::t(ctx, "新建文件", "New File"));
                        ui.add_space(4.0);
                        modal_desc(ui, &style, &parent_dir.display().to_string());
                    });
                });
                ui.add_space(10.0);
                let mut out = crate::ui::centered_singleline(input)
                    .desired_width(ui.available_width())
                    .hint_text(crate::ui::i18n::t(ctx, "文件名", "File name"))
                    .show(ui);
                if *just_opened {
                    out.response.request_focus();
                    let len = input.chars().count();
                    out.state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(0),
                        CCursor::new(len),
                    )));
                    out.state.store(ctx, out.response.id);
                    *just_opened = false;
                }
                if out.response.changed() {
                    *error = None;
                }
                if let Some(err) = error.as_deref() {
                    ui.add_space(6.0);
                    ui.colored_label(Color32::from_rgb(220, 100, 100), err);
                }
                ui.add_space(14.0);
                modal_button_row(ui, |ui| {
                    if ui.add(modal_primary_button(&style, crate::ui::i18n::t(ctx, "创建", "Create"))).clicked() {
                        confirm = true;
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                        cancel = true;
                    }
                });
                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if confirm {
                    match validate_entry_name(input) {
                        Ok(valid) => {
                            let name = valid.to_string();
                            surrender_current_focus(ctx);
                            action = DialogAction::SubmitNewFile {
                                pane: *pane,
                                tab_id: *tab_id,
                                parent_dir: parent_dir.clone(),
                                name,
                            };
                        }
                        Err(msg) => *error = Some(msg),
                    }
                }
            }
            ActiveModal::ConfirmPermanentDelete {
                pane,
                tab_id,
                source_dir,
                paths,
            } => {
                // Never allow pressing Enter to trigger irreversible permanent deletion.
                let mut confirm = false;
                let mut cancel = false;
                let heading = if paths.len() == 1 {
                    let name = paths[0]
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| paths[0].display().to_string());
                    match crate::ui::i18n::current_language(ctx) {
                        crate::state::persist::Language::ZhCn => {
                            format!("确定永久删除 “{name}”？")
                        }
                        crate::state::persist::Language::EnUs => {
                            format!("Permanently delete “{name}”?")
                        }
                    }
                } else {
                    match crate::ui::i18n::current_language(ctx) {
                        crate::state::persist::Language::ZhCn => {
                            format!("确定永久删除这 {} 个项目？", paths.len())
                        }
                        crate::state::persist::Language::EnUs => {
                            format!("Permanently delete {} items?", paths.len())
                        }
                    }
                };
                ui.horizontal(|ui| {
                    modal_icon_badge(
                        ui,
                        Icon::TriangleAlert,
                        style.badge_destructive_bg,
                        style.badge_destructive_fg,
                    );
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(360.0);
                        modal_title(ui, &style, &heading);
                        ui.add_space(6.0);
                        modal_desc(ui, &style, crate::ui::i18n::t(ctx, "直接删除，无法从回收站恢复。", "Delete permanently. This cannot be undone."));
                    });
                });
                ui.add_space(16.0);
                modal_button_row(ui, |ui| {
                    if ui
                        .add(modal_destructive_button(&style, crate::ui::i18n::t(ctx, "永久删除", "Delete Permanently")))
                        .clicked()
                    {
                        confirm = true;
                    }
                    ui.add_space(8.0);
                    if ui.add(modal_secondary_button(&style, crate::ui::i18n::t(ctx, "取消", "Cancel"))).clicked() {
                        cancel = true;
                    }
                });
                if cancel {
                    surrender_current_focus(ctx);
                    action = DialogAction::Cancel;
                } else if confirm {
                    surrender_current_focus(ctx);
                    action = DialogAction::SubmitPermanentDelete {
                        pane: *pane,
                        tab_id: *tab_id,
                        source_dir: source_dir.clone(),
                        paths: paths.clone(),
                    };
                }
            }
        });

    action
}

fn active_modal_style(ctx: &egui::Context) -> ModalStyle {
    let mode = if ctx.global_style().visuals.dark_mode {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    modal_style(mode, current_accent_color(ctx))
}

/// Renders a macOS NSAlert/Sheet-style centered modal card with backdrop scrim.
fn show_macos_modal(
    ctx: &egui::Context,
    style: &ModalStyle,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let screen_rect = ctx.content_rect();
    egui::Area::new(egui::Id::unique("luna_modal_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen_rect.min)
        .show(ctx, |ui| {
            ui.allocate_rect(screen_rect, egui::Sense::click());
            ui.painter()
                .rect_filled(screen_rect, 0.0, style.backdrop_scrim);
        });

    let frame = egui::Frame::window(&ctx.global_style())
        .fill(style.card_bg)
        .stroke(style.card_stroke)
        .corner_radius(CornerRadius::same(style.card_corner_radius))
        .inner_margin(style.card_padding)
        .shadow(style.card_shadow);

    egui::Window::new("luna_modal")
        .id(egui::Id::unique("luna_active_modal_window"))
        .order(egui::Order::Foreground)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .auto_sized()
        .anchor(egui::Align2::CENTER_CENTER, [0.0, -16.0])
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width);
            let ui_style = ui.style_mut();
            ui_style.spacing.button_padding = style.button_padding;
            ui_style.visuals.widgets.inactive.corner_radius =
                CornerRadius::same(style.button_corner_radius);
            ui_style.visuals.widgets.inactive.weak_bg_fill = style.secondary_fill;
            ui_style.visuals.widgets.inactive.bg_stroke = style.secondary_stroke;
            ui_style.visuals.widgets.inactive.expansion = 0.0;
            ui_style.visuals.widgets.hovered.corner_radius =
                CornerRadius::same(style.button_corner_radius);
            ui_style.visuals.widgets.hovered.weak_bg_fill = style.secondary_hover_fill;
            ui_style.visuals.widgets.hovered.bg_stroke = style.secondary_stroke;
            ui_style.visuals.widgets.hovered.expansion = 0.0;
            ui_style.visuals.widgets.active.corner_radius =
                CornerRadius::same(style.button_corner_radius);
            ui_style.visuals.widgets.active.bg_stroke = style.secondary_stroke;
            ui_style.visuals.widgets.active.expansion = 0.0;
            ui_style.visuals.widgets.open.expansion = 0.0;
            ui_style.visuals.widgets.noninteractive.expansion = 0.0;
            ui_style.visuals.extreme_bg_color = style.input_bg;
            ui_style.visuals.selection.stroke = egui::Stroke::new(1.0, style.input_focus_stroke);
            add_contents(ui);
        });
}

fn settings_option_pill(
    ui: &mut egui::Ui,
    style: &ModalStyle,
    selected: bool,
    label: &str,
) -> egui::Response {
    let mut btn = egui::Button::selectable(selected, label)
        .frame(true)
        .frame_when_inactive(true)
        .corner_radius(CornerRadius::same(style.button_corner_radius));
    if selected {
        btn = btn
            .fill(style.badge_accent_bg)
            .stroke(egui::Stroke::new(1.0, style.input_focus_stroke));
    } else {
        btn = btn.stroke(style.secondary_stroke);
    }
    ui.add(btn)
}

fn modal_icon_badge(ui: &mut egui::Ui, icon: Icon, bg: Color32, fg: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), bg);
        let font_id = egui::FontId::new(22.0, lucide_family());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon.unicode(),
            font_id,
            fg,
        );
    }
}

fn modal_title(ui: &mut egui::Ui, style: &ModalStyle, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .size(16.0)
                .strong()
                .color(style.title_color),
        )
        .wrap(),
    );
}

fn modal_desc(ui: &mut egui::Ui, style: &ModalStyle, text: &str) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .size(13.5)
                .color(style.description_color),
        )
        .wrap(),
    );
}

fn modal_primary_button(style: &ModalStyle, label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label).color(style.primary_fg))
        .fill(style.primary_fill)
        .corner_radius(CornerRadius::same(style.button_corner_radius))
        .min_size(egui::vec2(style.button_min_width, 28.0))
}

fn modal_destructive_button(style: &ModalStyle, label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label).color(style.destructive_fg))
        .fill(style.destructive_fill)
        .corner_radius(CornerRadius::same(style.button_corner_radius))
        .min_size(egui::vec2(style.button_min_width, 28.0))
}

fn modal_secondary_button(style: &ModalStyle, label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label).color(style.secondary_fg))
        .fill(style.secondary_fill)
        .stroke(style.secondary_stroke)
        .corner_radius(CornerRadius::same(style.button_corner_radius))
        .min_size(egui::vec2(style.button_min_width, 28.0))
}

fn modal_button_row(ui: &mut egui::Ui, add_buttons: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 28.0),
        egui::Layout::right_to_left(egui::Align::Center),
        add_buttons,
    );
}

fn modal_section_title(ui: &mut egui::Ui, style: &ModalStyle, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(14.5)
            .strong()
            .color(style.title_color),
    );
}

fn modal_table_colors(is_dark: bool) -> (Color32, Color32) {
    if is_dark {
        (Color32::from_white_alpha(26), Color32::from_white_alpha(10))
    } else {
        (Color32::from_black_alpha(24), Color32::from_black_alpha(8))
    }
}

#[allow(clippy::too_many_arguments)]
fn render_bordered_two_col_table(
    ui: &mut egui::Ui,
    table_width: f32,
    col1_w: f32,
    row_h: f32,
    headers: (&str, &str),
    rows: &[(&str, &str)],
    border_color: Color32,
    header_fill: Color32,
    style: &ModalStyle,
    col1_mono: bool,
) {
    let total_rows = rows.len() + 1;
    let (table_rect, _) = ui.allocate_exact_size(
        egui::vec2(table_width, row_h * total_rows as f32),
        egui::Sense::hover(),
    );
    if !ui.is_rect_visible(table_rect) {
        return;
    }

    let painter = ui.painter();
    let stroke = egui::Stroke::new(1.0, border_color);
    let header_rect =
        egui::Rect::from_min_size(table_rect.min, egui::vec2(table_width, row_h));
    painter.rect_filled(
        header_rect,
        CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        header_fill,
    );
    painter.rect_stroke(
        table_rect,
        CornerRadius::same(6),
        stroke,
        egui::StrokeKind::Inside,
    );

    let split_x = table_rect.left() + col1_w;
    painter.vline(split_x, table_rect.y_range(), stroke);
    for i in 1..total_rows {
        let y = table_rect.top() + row_h * i as f32;
        painter.hline(table_rect.x_range(), y, stroke);
    }

    let mut draw_cell = |row_idx: usize,
                         col_idx: usize,
                         text: &str,
                         size: f32,
                         bold: bool,
                         mono: bool,
                         color: Color32| {
        let cell_rect = if col_idx == 0 {
            egui::Rect::from_min_max(
                egui::pos2(
                    table_rect.left() + 10.0,
                    table_rect.top() + row_h * row_idx as f32,
                ),
                egui::pos2(
                    split_x - 8.0,
                    table_rect.top() + row_h * (row_idx + 1) as f32,
                ),
            )
        } else {
            egui::Rect::from_min_max(
                egui::pos2(
                    split_x + 10.0,
                    table_rect.top() + row_h * row_idx as f32,
                ),
                egui::pos2(
                    table_rect.right() - 10.0,
                    table_rect.top() + row_h * (row_idx + 1) as f32,
                ),
            )
        };
        let mut rt = egui::RichText::new(text).size(size).color(color);
        if bold {
            rt = rt.strong();
        }
        if mono {
            rt = rt.monospace();
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(cell_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.add(egui::Label::new(rt).truncate().selectable(false));
    };

    draw_cell(0, 0, headers.0, 12.5, true, false, style.title_color);
    draw_cell(0, 1, headers.1, 12.5, true, false, style.title_color);
    for (idx, (c1, c2)) in rows.iter().enumerate() {
        draw_cell(idx + 1, 0, c1, 12.5, false, col1_mono, style.title_color);
        draw_cell(idx + 1, 1, c2, 12.5, false, false, style.description_color);
    }
}

fn modal_close_x_button(ui: &mut egui::Ui, style: &ModalStyle) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            style.secondary_hover_fill
        } else if resp.hovered() {
            style.secondary_fill
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), bg);
        }
        let fg = if resp.hovered() {
            style.title_color
        } else {
            style.description_color
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            Icon::X.unicode(),
            egui::FontId::new(15.0, lucide_family()),
            fg,
        );
    }
    let close_tip = crate::ui::i18n::t(&resp.ctx, "关闭 (Esc)", "Close (Esc)");
    resp.on_hover_text(close_tip)
}

fn surrender_current_focus(ctx: &egui::Context) {
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
}

/// Computes character count of the stem for files (before the last `.ext`),
/// or the full name for directories and dotfiles without an extra extension.
pub fn initial_selection_char_len(name: &str, is_dir: bool) -> usize {
    if is_dir {
        return name.chars().count();
    }
    if let Some(dot_byte_idx) = name.rfind('.')
        && dot_byte_idx > 0
    {
        return name[..dot_byte_idx].chars().count();
    }
    name.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_app_icon_bytes_succeeds_for_bundled_jpeg() {
        let color_img =
            decode_app_icon_color_image(APP_ICON_BYTES).expect("bundled app icon should decode");
        assert!(color_img.resolution()[0] > 0 && color_img.resolution()[1] > 0);
        assert_eq!(
            color_img.pixels().len(),
            color_img.resolution()[0] * color_img.resolution()[1]
        );
    }

    #[test]
    fn load_app_icon_data_returns_valid_rgba_icon() {
        let icon = load_app_icon_data().expect("bundled app icon should produce IconData");
        assert_eq!(icon.width, 512);
        assert_eq!(icon.height, 512);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        // Outer corners must be transparent (macOS HIG inset + rounded corners).
        assert_eq!(icon.rgba[3], 0);
        // Center pixel must be opaque.
        let center_idx = (((icon.height / 2) * icon.width + (icon.width / 2)) * 4 + 3) as usize;
        assert_eq!(icon.rgba[center_idx], 255);
    }

    #[test]
    fn confirm_trash_modal_height_does_not_jitter_on_cancel_hover() {
        let ctx = egui::Context::default();
        crate::ui::fonts::setup_custom_fonts(&ctx);
        let mut modal = ActiveModal::ConfirmTrash {
            pane: PaneSide::Left,
            tab_id: 1,
            source_dir: PathBuf::from("/tmp"),
            paths: vec![PathBuf::from("/tmp/LUNA苏州20261008")],
        };

        let mut rects = Vec::new();
        let mut cancel_pos = None;
        for frame in 0..8 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1120.0, 720.0),
                )),
                ..Default::default()
            };
            if frame >= 3
                && let Some(pos) = cancel_pos
            {
                input.events.push(egui::Event::PointerMoved(pos));
            }
            let mut out = ctx.run_ui(input, |ui| {
                crate::ui::theme::apply_theme(
                    ui.ctx(),
                    ThemeMode::Dark,
                    crate::state::persist::AccentColor::LunaPurple,
                );
                let _ = render_modal(
                    ui.ctx(),
                    &mut modal,
                    &UpdateStatus::Idle,
                    &InstallTarget::Unsupported("test".to_string()),
                    &mut String::new(),
                );
            });
            out.textures_delta.clear();
            let win_rect = ctx.memory(|m| {
                m.area_rect(egui::Id::unique("luna_active_modal_window"))
            });
            if let Some(r) = win_rect {
                // Cancel button sits left of the destructive button (~166px from right edge).
                cancel_pos = Some(egui::pos2(r.right() - 166.0, r.bottom() - 34.0));
                rects.push((frame, r.min.y, r.max.y, r.height()));
            }
        }
        assert!(rects.len() >= 4);
        let stable_h = rects[2].3;
        for (frame, _min_y, _max_y, h) in &rects[2..] {
            assert!(
                (*h - stable_h).abs() < 0.01,
                "frame {frame} height {h} != {stable_h}; rects={rects:?}"
            );
        }
    }

    #[test]
    fn decode_app_icon_bytes_returns_none_for_empty_or_corrupt_data() {
        assert!(decode_app_icon_color_image(&[]).is_none());
        assert!(decode_app_icon_color_image(b"not-a-valid-jpeg-image").is_none());
    }

    #[test]
    fn preview_settings_modal_width_and_height_do_not_jitter_on_option_hover() {
        let ctx = egui::Context::default();
        crate::ui::fonts::setup_custom_fonts(&ctx);
        let mut modal = ActiveModal::PreviewSettings {
            draft: PreviewSettings::default(),
            ffmpeg_status: "已检测到 ffmpeg / ffprobe (/opt/homebrew/bin/ffmpeg)".to_string(),
        };

        let mut rects = Vec::new();
        for frame in 0..14 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1120.0, 720.0),
                )),
                ..Default::default()
            };
            // Sweep pointer horizontally across the modal option rows and scrollbar area.
            if frame >= 3 {
                let x = 310.0 + ((frame - 3) as f32) * 48.0;
                let y = 430.0 + ((frame % 3) as f32) * 26.0;
                input.events.push(egui::Event::PointerMoved(egui::pos2(x, y)));
            }
            let mut out = ctx.run_ui(input, |ui| {
                crate::ui::theme::apply_theme(
                    ui.ctx(),
                    ThemeMode::Dark,
                    crate::state::persist::AccentColor::LunaPurple,
                );
                let _ = render_modal(
                    ui.ctx(),
                    &mut modal,
                    &UpdateStatus::Idle,
                    &InstallTarget::Unsupported("test".to_string()),
                    &mut String::new(),
                );
            });
            out.textures_delta.clear();

            if let Some(r) = ctx.memory(|m| m.area_rect(egui::Id::unique("luna_active_modal_window")))
            {
                rects.push((frame, r.min.x, r.max.x, r.width(), r.height()));
            }
        }

        assert!(rects.len() >= 10);
        let (_, base_min_x, base_max_x, base_w, base_h) = rects[2];
        for &(frame, min_x, max_x, w, h) in &rects[2..] {
            assert!(
                (w - base_w).abs() < 0.01
                    && (h - base_h).abs() < 0.01
                    && (min_x - base_min_x).abs() < 0.01
                    && (max_x - base_max_x).abs() < 0.01,
                "frame {frame} modal rect jittered: got ({min_x}, {max_x}, {w}x{h}), expected ({base_min_x}, {base_max_x}, {base_w}x{base_h}); all={rects:?}"
            );
        }
    }

    #[test]
    fn permanent_delete_ignores_enter_and_properties_cancels_on_esc() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::fonts::build_font_definitions(&[]));
        let mut mirror = String::new();
        let target = InstallTarget::Unsupported("test".to_string());

        let mut perm_modal = ActiveModal::ConfirmPermanentDelete {
            pane: PaneSide::Left,
            tab_id: 1,
            source_dir: PathBuf::from("/tmp"),
            paths: vec![PathBuf::from("/tmp/do_not_delete.txt")],
        };
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events: vec![egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                let action = render_modal(
                    ui.ctx(),
                    &mut perm_modal,
                    &UpdateStatus::Idle,
                    &target,
                    &mut mirror,
                );
                assert!(
                    matches!(action, DialogAction::None),
                    "Enter must NEVER confirm permanent deletion"
                );
            },
        );
        out.textures_delta.clear();

        let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut props_modal = ActiveModal::Properties {
            request_id: 1,
            path: PathBuf::from("/tmp"),
            properties: None,
            cancel_flag: std::sync::Arc::clone(&cancel_flag),
        };
        let mut out2 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                let action = render_modal(
                    ui.ctx(),
                    &mut props_modal,
                    &UpdateStatus::Idle,
                    &target,
                    &mut mirror,
                );
                assert!(matches!(action, DialogAction::Cancel));
            },
        );
        out2.textures_delta.clear();
        assert!(
            cancel_flag.load(std::sync::atomic::Ordering::Relaxed),
            "Esc closing Properties modal must cancel background scan"
        );
    }
}

use crate::io::ops::validate_entry_name;
use crate::io::rename::{build_rename_plan, RenameItemStatus, RenamePlan};
use crate::io::updater::{GITHUB_OWNER, GITHUB_REPO};
use crate::io::ConflictResolution;
use crate::state::persist::ThemeMode;
use crate::state::{ActiveModal, PaneSide, UpdateStatus};
use crate::ui::pane_view::{format_bytes, format_modified};
use crate::ui::theme::{current_accent_color, palette_with_accent};
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, Key, Modifiers};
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

fn about_icon_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let key = egui::Id::new("luna_about_app_icon_tex");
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
    DownloadUpdate {
        url: String,
        file_name: String,
    },
    CancelUpdateDownload,
    OpenUrl(String),
    RevealDownloadedUpdate(PathBuf),
}

/// Renders the currently active modal dialog (if any) with live online update state.
pub fn render_modal(
    ctx: &egui::Context,
    modal: &mut ActiveModal,
    update_status: &UpdateStatus,
    update_mirror_input: &mut String,
) -> DialogAction {
    let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if esc_pressed {
        surrender_current_focus(ctx);
        if let ActiveModal::Conflict { task_id, .. } = modal {
            return DialogAction::ResolveConflict {
                task_id: *task_id,
                resolution: ConflictResolution::CancelTask,
            };
        }
        return DialogAction::Cancel;
    }

    let enter_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));

    let title = match modal {
        ActiveModal::Mkdir { .. } => "New Folder",
        ActiveModal::Rename { .. } => "Rename",
        ActiveModal::ConfirmTrash { .. } => "Move to Trash",
        ActiveModal::ConfirmTransfer { is_move, .. } => {
            if *is_move {
                "Move Items (F6)"
            } else {
                "Copy Items (F5)"
            }
        }
        ActiveModal::Conflict { .. } => "File Conflict",
        ActiveModal::MultiRename { .. } => "Multi-Rename Tool (Regex)",
        ActiveModal::ShortcutsHelp => "Keyboard Shortcuts",
        ActiveModal::About => "About Luna Commander",
    };

    let mut action = DialogAction::None;

    let mut window = egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]);
    if matches!(modal, ActiveModal::MultiRename { .. }) {
        window = window.fixed_size([620.0, 440.0]);
    } else if matches!(modal, ActiveModal::ShortcutsHelp) {
        window = window.fixed_size([480.0, 400.0]);
    } else if matches!(modal, ActiveModal::About) {
        window = window.fixed_size([520.0, 0.0]);
    } else {
        window = window.fixed_size([360.0, 0.0]);
    }

    window.show(ctx, |ui| match modal {
            ActiveModal::Mkdir {
                pane,
                tab_id,
                parent_dir,
                input,
                error,
                just_opened,
            } => {
                ui.label(format!("Create in: {}", parent_dir.display()));
                ui.add_space(6.0);

                let output = crate::ui::centered_singleline(input)
                    .desired_width(ui.available_width())
                    .hint_text("Folder name")
                    .show(ui);

                if *just_opened {
                    output.response.request_focus();
                    *just_opened = false;
                }

                if let Some(err_msg) = error.as_deref() {
                    ui.add_space(4.0);
                    ui.colored_label(Color32::from_rgb(220, 90, 90), err_msg);
                }

                ui.add_space(8.0);
                let mut confirm = enter_pressed;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    if ui.add(primary_confirm_button(ctx, "Create")).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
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
                ui.label(format!("Rename: {original_name}"));
                ui.add_space(6.0);

                let mut output = crate::ui::centered_singleline(input)
                    .desired_width(ui.available_width())
                    .hint_text("New name")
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
                    ui.add_space(4.0);
                    ui.colored_label(Color32::from_rgb(220, 90, 90), err_msg);
                }

                ui.add_space(8.0);
                let mut confirm = enter_pressed;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    if ui.add(primary_confirm_button(ctx, "Rename")).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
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
                if paths.len() == 1 {
                    let name = paths[0]
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| paths[0].to_string_lossy().into_owned());
                    ui.label(format!(
                        "Move \"{name}\" to the system Trash / Recycle Bin?"
                    ));
                } else {
                    ui.label(format!(
                        "Move {} items to the system Trash / Recycle Bin?",
                        paths.len()
                    ));
                    ui.add_space(4.0);
                    const PREVIEW_LIMIT: usize = 5;
                    for p in paths.iter().take(PREVIEW_LIMIT) {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| p.to_string_lossy().into_owned());
                        ui.label(format!("• {name}"));
                    }
                    if paths.len() > PREVIEW_LIMIT {
                        ui.label(format!("... and {} more", paths.len() - PREVIEW_LIMIT));
                    }
                }

                ui.add_space(4.0);
                ui.weak("Items will be moved to the OS Trash / Recycle Bin (not permanently deleted).");
                ui.add_space(8.0);

                let mut confirm = enter_pressed;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    if ui.add(primary_confirm_button(ctx, "Move to Trash")).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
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
                let verb = if *is_move { "Move" } else { "Copy" };
                ui.label(format!(
                    "{verb} {} item(s) to:\n{}",
                    sources.len(),
                    target_dir.display()
                ));
                ui.add_space(8.0);

                let mut confirm = enter_pressed;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    if ui.add(primary_confirm_button(ctx, verb)).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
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
            ActiveModal::Conflict {
                task_id,
                conflict,
                rename_input,
                rename_mode,
                error,
                just_opened,
            } => {
                let kind_label = if conflict.is_dir { "Folder" } else { "File" };
                ui.label(format!(
                    "{kind_label} already exists at destination:"
                ));
                ui.strong(conflict.target_path.to_string_lossy().as_ref());
                ui.add_space(6.0);

                ui.columns(2, |cols| {
                    cols[0].group(|ui| {
                        ui.strong("Source");
                        ui.weak(conflict.source_path.to_string_lossy().as_ref());
                        ui.label(format!(
                            "Size: {}",
                            conflict
                                .source_size
                                .map(format_bytes)
                                .unwrap_or_else(|| "<DIR>".to_string())
                        ));
                        ui.label(format!(
                            "Modified: {}",
                            format_modified(conflict.source_modified)
                        ));
                    });
                    cols[1].group(|ui| {
                        ui.strong("Destination");
                        ui.label(format!(
                            "Size: {}",
                            conflict
                                .target_size
                                .map(format_bytes)
                                .unwrap_or_else(|| "<DIR>".to_string())
                        ));
                        ui.label(format!(
                            "Modified: {}",
                            format_modified(conflict.target_modified)
                        ));
                    });
                });

                ui.add_space(8.0);

                if *rename_mode {
                    let output = crate::ui::centered_singleline(rename_input)
                        .desired_width(ui.available_width())
                        .hint_text("New name")
                        .show(ui);

                    if *just_opened {
                        output.response.request_focus();
                        *just_opened = false;
                    }

                    if let Some(err_msg) = error.as_deref() {
                        ui.add_space(4.0);
                        ui.colored_label(Color32::from_rgb(220, 90, 90), err_msg);
                    }

                    ui.add_space(6.0);
                    let mut submit_rename = enter_pressed;
                    ui.horizontal(|ui| {
                        if ui.add(primary_confirm_button(ctx, "Apply Rename")).clicked() {
                            submit_rename = true;
                        }
                        if ui.button("Suggest").clicked() {
                            *rename_input = conflict.suggested_name.clone();
                            *error = None;
                        }
                        if ui.button("Back").clicked() {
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

                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Overwrite (O)").clicked() {
                            chosen = Some(ConflictResolution::Overwrite);
                        }
                        if ui.button("Overwrite All (A)").clicked() {
                            chosen = Some(ConflictResolution::OverwriteAll);
                        }
                        if ui.button("Skip (S)").clicked() {
                            chosen = Some(ConflictResolution::Skip);
                        }
                        if ui.button("Skip All (K)").clicked() {
                            chosen = Some(ConflictResolution::SkipAll);
                        }
                        if ui.button("Rename (R)").clicked() {
                            *rename_mode = true;
                            *just_opened = true;
                        }
                        if ui.button("Cancel Task (Esc)").clicked() {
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
                let mut changed = false;

                crate::ui::centered_row(ui, 28.0, |ui| {
                    ui.label("Pattern (Regex):");
                    let pat_resp = ui.add(
                        crate::ui::centered_singleline(&mut options.pattern)
                            .desired_width(ui.available_width())
                            .hint_text(r"e.g. photo_(\d+)"),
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
                    ui.label("Replace with:   ");
                    let rep_resp = ui.add(
                        crate::ui::centered_singleline(&mut options.replacement)
                            .desired_width(ui.available_width())
                            .hint_text(r"e.g. img_$1"),
                    );
                    if rep_resp.changed() {
                        changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    if ui
                        .checkbox(&mut options.case_insensitive, "Case insensitive")
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut options.replace_all, "Replace all")
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut options.stem_only, "Stem only (keep extension)")
                        .changed()
                    {
                        changed = true;
                    }
                });

                if changed {
                    *plan = build_rename_plan(targets, existing_siblings, options);
                }

                if let Some(ref err) = plan.regex_error {
                    ui.colored_label(Color32::from_rgb(220, 90, 90), format!("Regex error: {err}"));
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
                        ui.colored_label(
                            Color32::from_rgb(220, 90, 90),
                            format!("{valid_count} ready, {error_count} error/conflict(s)"),
                        );
                    } else {
                        ui.weak(format!(
                            "{} item(s), {valid_count} will be renamed",
                            plan.rows.len()
                        ));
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
                                    ui.strong("Old Name");
                                });
                                header.col(|ui| {
                                    ui.strong("New Name");
                                });
                                header.col(|ui| {
                                    ui.strong("Status");
                                });
                            })
                            .body(|body| {
                                body.rows(20.0, plan.rows.len(), |mut row| {
                                    let Some(item) = plan.rows.get(row.index()) else {
                                        return;
                                    };
                                    let (status_text, color) = match &item.status {
                                        RenameItemStatus::Unchanged => {
                                            ("Unchanged".to_string(), Color32::GRAY)
                                        }
                                        RenameItemStatus::Valid => (
                                            "Valid".to_string(),
                                            Color32::from_rgb(100, 200, 120),
                                        ),
                                        RenameItemStatus::EmptyName => (
                                            "Empty name".to_string(),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::InvalidPath(e) => (
                                            format!("Invalid: {e}"),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::InvalidRegex(_) => (
                                            "Invalid regex".to_string(),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::ConflictExisting => (
                                            "Conflict (exists)".to_string(),
                                            Color32::from_rgb(220, 90, 90),
                                        ),
                                        RenameItemStatus::ConflictDuplicate => (
                                            "Duplicate target".to_string(),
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

                ui.add_space(6.0);
                let mut cancel = false;
                let mut execute = false;
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            plan.can_execute(),
                            primary_confirm_button(ctx, "Execute Rename"),
                        )
                        .clicked()
                    {
                        execute = true;
                    }
                    if ui.button("Cancel (Esc)").clicked() {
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
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (group, bindings) in [
                            (
                                "Navigation & Panes",
                                &[
                                    ("Tab", "Switch active pane (Left / Right)"),
                                    ("Up / Down / PgUp / PgDn / Home / End", "Move cursor"),
                                    ("Enter", "Open directory / archive / file"),
                                    ("Backspace", "Go to parent directory / exit archive"),
                                    ("Cmd/Ctrl + L", "Edit path bar"),
                                    ("Cmd/Ctrl + R", "Refresh active directory"),
                                ][..],
                            ),
                            (
                                "Selection & Tabs",
                                &[
                                    ("Space / Insert", "Toggle selection & advance"),
                                    ("Cmd/Ctrl + A", "Select all visible items"),
                                    ("Cmd/Ctrl + T / W", "New / Close tab"),
                                    ("Cmd/Ctrl + Tab", "Next / Previous tab"),
                                    ("Cmd/Ctrl + G or /", "Quick filter current directory"),
                                ][..],
                            ),
                            (
                                "File Operations & Tools",
                                &[
                                    ("F3 / Ctrl+Q", "Toggle Quick View / Preview"),
                                    ("F4", "Open in system default app"),
                                    ("F5 / F6", "Copy (or Extract) / Move to opposite pane"),
                                    ("F7", "New folder"),
                                    ("F2 / Shift+F6", "Rename entry"),
                                    ("Cmd/Ctrl + M", "Multi-Rename Tool (Regex)"),
                                    ("F8 / Delete", "Move to OS Trash / Recycle Bin"),
                                    ("Cmd/Ctrl + F", "Recursive search panel"),
                                ][..],
                            ),
                        ] {
                            ui.strong(group);
                            for (key, desc) in bindings {
                                ui.horizontal(|ui| {
                                    ui.monospace(*key);
                                    ui.label("—");
                                    ui.label(*desc);
                                });
                            }
                            ui.add_space(6.0);
                        }
                    });
                ui.add_space(6.0);
                if ui.button("Close (Esc)").clicked() || enter_pressed {
                    action = DialogAction::Cancel;
                }
            }
            ActiveModal::About => {
                ui.horizontal(|ui| {
                    if let Some(tex) = about_icon_texture(ctx) {
                        ui.add(
                            egui::Image::new((tex.id(), egui::vec2(72.0, 72.0)))
                                .corner_radius(14.0),
                        );
                        ui.add_space(14.0);
                    }
                    ui.vertical(|ui| {
                        ui.heading("Luna Commander");
                        ui.horizontal(|ui| {
                            ui.strong(format!("版本 v{}", env!("CARGO_PKG_VERSION")));
                            ui.weak("·");
                            ui.weak("Rust 2024 Edition");
                        });
                        ui.add_space(2.0);
                        ui.weak("跨平台双栏文件管理器（macOS / Windows / Linux）");
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.strong("基本功能");
                ui.add_space(4.0);
                for feat in [
                    "• 双栏对称浏览、独立多标签页、可折叠侧边导航栏与路径面包屑",
                    "• 虚拟化高性能文件列表，支持 Cmd 多选、Shift 连选、快速过滤与多列排序",
                    "• 非阻塞后台文件任务：复制 (F5)、跨卷移动 (F6)、新建 (F7)、正则批量重命名与回收站 (F8)",
                    "• 内置右侧预览窗口（文本虚拟滚动、图片解码/缩放/1:1/拖拽）与系统默认程序查看 (F4)",
                    "• Zip / Tar.gz 归档只读浏览与提取、后台递归搜索及实时目录监听自动刷新",
                ] {
                    ui.label(feat);
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.strong("技术栈");
                ui.add_space(4.0);
                egui::Grid::new("about_tech_stack_grid")
                    .num_columns(2)
                    .spacing([14.0, 5.0])
                    .show(ui, |ui| {
                        for (category, stack) in [
                            ("语言与构建", "Pure Rust (2024 Edition) · Cargo"),
                            ("UI 与渲染", "egui 0.36 · eframe 0.36 · egui_extras 0.36"),
                            ("图标与字体", "lucide-icons 1.87 · Sarasa SC (Ui / Gothic)"),
                            ("异步通信", "crossbeam-channel 0.5（后台 I/O 线程解耦）"),
                            ("系统与监听", "notify 8 · trash 5 · directories 6"),
                            ("图像与文本", "image 0.25 · regex 1.13"),
                            ("归档处理", "zip 9.9 · flate2 1.1 · tar 0.4"),
                            ("状态持久化", "serde 1.0 · serde_json 1.0"),
                        ] {
                            ui.strong(category);
                            ui.label(stack);
                            ui.end_row();
                        }
                    });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.strong("在线更新 (GitHub Releases)");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let releases_url =
                            format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases");
                        if ui.link("打开发布页").clicked() {
                            action = DialogAction::OpenUrl(releases_url);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("镜像前缀 (可选):");
                    ui.add_sized(
                        [260.0, 24.0],
                        crate::ui::centered_singleline(update_mirror_input)
                            .hint_text("例如 https://ghfast.top/"),
                    );
                    let is_busy = matches!(
                        update_status,
                        UpdateStatus::Checking | UpdateStatus::Downloading { .. }
                    );
                    if ui
                        .add_enabled(!is_busy, primary_confirm_button(ctx, "检查更新"))
                        .clicked()
                    {
                        action = DialogAction::CheckForUpdates;
                    }
                });
                ui.add_space(6.0);
                match update_status {
                    UpdateStatus::Idle => {
                        ui.weak("支持自动读取环境变量代理（HTTPS_PROXY / HTTP_PROXY）及可选镜像加速。");
                    }
                    UpdateStatus::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("正在连接 GitHub 检查最新版本...");
                        });
                    }
                    UpdateStatus::UpToDate { checked_version } => {
                        ui.colored_label(
                            Color32::from_rgb(46, 160, 67),
                            format!("当前已是最新版本（v{checked_version}）。"),
                        );
                    }
                    UpdateStatus::Available(info) => {
                        ui.colored_label(
                            Color32::from_rgb(46, 160, 67),
                            format!("发现新版本：{} (v{})", info.tag_name, info.version),
                        );
                        if !info.notes.trim().is_empty() {
                            let preview: String =
                                info.notes.trim().lines().take(3).collect::<Vec<_>>().join("\n");
                            ui.add_space(2.0);
                            ui.weak(preview);
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if let Some(asset) = &info.asset {
                                let size_text = format_bytes(asset.size);
                                if ui
                                    .add(primary_confirm_button(
                                        ctx,
                                        &format!("下载安装包 ({size_text})"),
                                    ))
                                    .clicked()
                                {
                                    action = DialogAction::DownloadUpdate {
                                        url: asset.download_url.clone(),
                                        file_name: asset.name.clone(),
                                    };
                                }
                            } else {
                                ui.weak("未匹配到当前平台的预编译安装包，请前往发布页手动下载。");
                            }
                            if ui.button("浏览器打开该版本").clicked() {
                                action = DialogAction::OpenUrl(info.html_url.clone());
                            }
                        });
                    }
                    UpdateStatus::Downloading { downloaded, total } => {
                        let frac = total
                            .filter(|&t| t > 0)
                            .map(|t| (*downloaded as f32 / t as f32).clamp(0.0, 1.0));
                        let label = match total {
                            Some(t) if *t > 0 => format!(
                                "正在下载：{} / {} ({:.0}%)",
                                format_bytes(*downloaded),
                                format_bytes(*t),
                                frac.unwrap_or(0.0) * 100.0
                            ),
                            _ => format!("正在下载：{}", format_bytes(*downloaded)),
                        };
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::ProgressBar::new(frac.unwrap_or(0.0))
                                    .desired_width(340.0)
                                    .text(label),
                            );
                            if ui.button("取消").clicked() {
                                action = DialogAction::CancelUpdateDownload;
                            }
                        });
                    }
                    UpdateStatus::Downloaded(path) => {
                        ui.colored_label(
                            Color32::from_rgb(46, 160, 67),
                            format!("下载完成：{}", path.display()),
                        );
                        ui.add_space(4.0);
                        if ui
                            .add(primary_confirm_button(ctx, "打开下载目录 / 安装包"))
                            .clicked()
                        {
                            action = DialogAction::RevealDownloadedUpdate(path.clone());
                        }
                    }
                    UpdateStatus::Error(err) => {
                        ui.colored_label(Color32::from_rgb(220, 75, 75), format!("更新失败：{err}"));
                        ui.weak("可尝试设置 HTTPS_PROXY 环境变量、填写镜像前缀，或点击右上角“打开发布页”手动下载。");
                    }
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(6.0);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("关闭 (Esc)").clicked() || enter_pressed {
                        action = DialogAction::Cancel;
                    }
                });
            }
        });

    action
}

fn primary_confirm_button(ctx: &egui::Context, label: &str) -> egui::Button<'static> {
    let mode = if ctx.global_style().visuals.dark_mode {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    let pal = palette_with_accent(mode, current_accent_color(ctx));
    egui::Button::new(egui::RichText::new(label).color(pal.accent_on_primary))
        .fill(pal.accent_primary)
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
fn initial_selection_char_len(name: &str, is_dir: bool) -> usize {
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
        assert!(color_img.size[0] > 0 && color_img.size[1] > 0);
        assert_eq!(
            color_img.pixels.len(),
            color_img.size[0] * color_img.size[1]
        );
    }

    #[test]
    fn decode_app_icon_bytes_returns_none_for_empty_or_corrupt_data() {
        assert!(decode_app_icon_color_image(&[]).is_none());
        assert!(decode_app_icon_color_image(b"not-a-valid-jpeg-image").is_none());
    }
}

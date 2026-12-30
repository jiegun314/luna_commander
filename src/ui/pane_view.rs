use crate::io::archive::is_supported_archive;
use crate::io::dir::entry_extension;
use crate::io::platform::DiskSpaceInfo;
use crate::io::DirEntryInfo;
use crate::state::actions::{can_execute_for_tab, AppAction};
use crate::state::pane::{
    split_breadcrumb_segments, PaneState, SortColumn, TabLockMode, ViewMode,
};
use crate::state::persist::{AccentColor, ColumnWidths, ThemeMode};
use crate::state::{
    is_valid_drop_target, DragDropState, DragItemPreview, DropTarget, InlineRenameState, PaneSide,
};
use crate::ui::dialogs::initial_selection_char_len;
use crate::ui::icons::{
    entry_icon, ghost_icon_button, icon_colored, icon_label_job, icon_rich_text,
    menu_icon_for_action, COMPACT_ICON_BUTTON_SIZE,
};
use crate::ui::theme::{
    clamp_row_height, classify_row_state, palette_with_accent, RowVisualState, ThemePalette,
    DEFAULT_TABLE_ROW_HEIGHT,
};
use egui::text::{CCursor, CCursorRange};
use egui::{Align, RichText, Sense, Stroke, Vec2};
use egui_extras::{Column, TableBuilder};
use lucide_icons::Icon;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Actions emitted by a pane's UI widgets to be handled by the app controller.
#[derive(Debug, Clone)]
pub enum PaneViewAction {
    FocusPane(PaneSide),
    SelectRow {
        side: PaneSide,
        row: usize,
        cmd_or_ctrl: bool,
        shift: bool,
    },
    OpenRow(PaneSide, usize),
    NavigateTo(PaneSide, PathBuf),
    NavigateToInput(PaneSide, String),
    GoParent(PaneSide),
    HistoryBack(PaneSide),
    HistoryForward(PaneSide),
    Refresh(PaneSide),
    ToggleHidden(PaneSide),
    ChangeSort(PaneSide, SortColumn),
    NewTab(PaneSide),
    CloseTab(PaneSide, usize),
    SwitchTab(PaneSide, usize),
    SetTabLock(PaneSide, usize, TabLockMode),
    ReturnToLockedDir(PaneSide, usize),
    ContextAppAction(PaneSide, AppAction),
    BeginDragCandidate {
        side: PaneSide,
        tab_id: u64,
        source_dir: PathBuf,
        press_pos: [f32; 2],
        items: Vec<DragItemPreview>,
    },
    SetDropHover(DropTarget),
    ScheduleInlineRename {
        side: PaneSide,
        tab_id: u64,
        from: PathBuf,
        is_dir: bool,
        name: String,
    },
    CommitInlineRename,
    CancelInlineRename,
    RequestThumbnail(PathBuf),
}

/// Configuration passed to `render_pane` from `AppState`.
pub struct PaneRenderConfig<'a> {
    pub is_active: bool,
    pub opp_in_archive: bool,
    pub modal_open: bool,
    pub column_widths: &'a ColumnWidths,
    pub column_reset_epoch: u64,
    pub theme_mode: ThemeMode,
    pub accent_color: AccentColor,
    pub file_list_font_size: f32,
    pub drag_drop: Option<&'a DragDropState>,
    pub thumbnails: Option<&'a std::collections::HashMap<PathBuf, (egui::TextureHandle, egui::Vec2)>>,
}

/// Renders one pane (path bar, virtualized file table, and status footer).
pub fn render_pane(
    ui: &mut egui::Ui,
    side: PaneSide,
    pane: &mut PaneState,
    inline_rename: &mut Option<InlineRenameState>,
    cfg: &PaneRenderConfig<'_>,
) -> Vec<PaneViewAction> {
    let mut actions = Vec::new();
    let is_active = cfg.is_active;
    let opp_in_archive = cfg.opp_in_archive;
    let modal_open = cfg.modal_open;
    let column_widths = cfg.column_widths;
    let pal = palette_with_accent(cfg.theme_mode, cfg.accent_color);
    let (pointer_pos, primary_pressed) =
        ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_pressed()));
    let mut hovered_folder_drop: Option<(egui::Rect, PathBuf, String)> = None;

    let border_color = if is_active {
        pal.active_border.gamma_multiply(0.55)
    } else {
        pal.inactive_border
    };
    let border_width = 1.0;
    let pane_fill = if is_active {
        pal.pane_bg
    } else {
        pal.inactive_pane_bg
    };

    let is_dark = cfg.theme_mode == ThemeMode::Dark;
    let body_bg_slot_holder: std::cell::Cell<Option<egui::layers::ShapeIdx>> =
        std::cell::Cell::new(None);
    let active_tab_rect_holder: std::cell::Cell<Option<egui::Rect>> = std::cell::Cell::new(None);
    let baseline_y_holder: std::cell::Cell<f32> = std::cell::Cell::new(0.0);

    let frame_resp = egui::Frame::new()
        .fill(egui::Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin {
            left: 8,
            right: 8,
            top: 0,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            body_bg_slot_holder.set(Some(ui.painter().add(egui::Shape::Noop)));

            // Per-pane independent compact folder-tab bar (pane outline traces active tab)
            const TAB_HEIGHT: f32 = 22.0;

            let active_tab_idx = pane.active_tab;
            let tab_summaries: Vec<(String, String, bool, TabLockMode, bool)> = pane
                .tabs
                .iter()
                .map(|t| {
                    let full = t.current_path.to_string_lossy().into_owned();
                    let title = t
                        .current_path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| full.clone());
                    let has_filter = !t.filter_text.trim().is_empty();
                    let can_return_locked = t.lock_mode == TabLockMode::LockedAllowChange
                        && t.locked_root.as_ref().is_some_and(|r| r != &t.current_path);
                    (title, full, has_filter, t.lock_mode, can_return_locked)
                })
                .collect();

            let mut active_tab_rect: Option<egui::Rect> = None;
            let active_tab_corners = egui::CornerRadius {
                nw: 5,
                ne: 5,
                sw: 0,
                se: 0,
            };
            let inactive_tab_corners = egui::CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            };
            let inactive_tab_bg = egui::Color32::TRANSPARENT;
            let inactive_tab_hover_bg = if is_dark {
                egui::Color32::from_white_alpha(18)
            } else {
                egui::Color32::from_black_alpha(14)
            };

            let scroll_max_width = (ui.available_width() - 26.0).max(60.0);
            let tab_row_resp = crate::ui::centered_row(ui, TAB_HEIGHT, |ui| {
                let scroll_out = egui::ScrollArea::horizontal()
                    .id_salt(("pane_tabs", side))
                    .max_width(scroll_max_width)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (idx, (title, full_path, has_filter, lock_mode, can_return_locked)) in
                                tab_summaries.iter().enumerate()
                            {
                                let selected = idx == active_tab_idx;
                                let is_locked = *lock_mode != TabLockMode::Unlocked;
                                let label = if *has_filter {
                                    format!("{title} [f]")
                                } else {
                                    title.clone()
                                };
                                let tooltip = match lock_mode {
                                    TabLockMode::Unlocked => full_path.clone(),
                                    TabLockMode::Locked => format!(
                                        "{full_path}\n{}",
                                        crate::ui::i18n::t(
                                            ui.ctx(),
                                            "[已锁定标签]",
                                            "[Locked tab]",
                                        )
                                    ),
                                    TabLockMode::LockedAllowChange => format!(
                                        "{full_path}\n{}",
                                        crate::ui::i18n::t(
                                            ui.ctx(),
                                            "[已锁定（允许目录变更）]",
                                            "[Locked (directory changes allowed)]",
                                        )
                                    ),
                                };
                                let (fill, corners, text_color) = if selected {
                                    (pane_fill, active_tab_corners, pal.text_primary)
                                } else {
                                    (inactive_tab_bg, inactive_tab_corners, pal.text_secondary)
                                };
                                let tab_frame = egui::Frame::new()
                                    .fill(fill)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(corners)
                                    .inner_margin(egui::Margin::symmetric(8, 0))
                                    .show(ui, |ui| {
                                        ui.set_height(TAB_HEIGHT);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            match lock_mode {
                                                TabLockMode::Locked => {
                                                    ui.add(
                                                        egui::Label::new(
                                                            icon_rich_text(Icon::Lock, 11.0)
                                                                .color(text_color),
                                                        )
                                                        .selectable(false),
                                                    );
                                                }
                                                TabLockMode::LockedAllowChange => {
                                                    ui.add(
                                                        egui::Label::new(
                                                            icon_rich_text(Icon::LockOpen, 11.0)
                                                                .color(text_color),
                                                        )
                                                        .selectable(false),
                                                    );
                                                }
                                                TabLockMode::Unlocked => {}
                                            }
                                            let mut title_rt =
                                                RichText::new(label).size(12.0).color(text_color);
                                            if selected {
                                                title_rt = title_rt.strong();
                                            }
                                            let tab_resp = ui
                                                .add(
                                                    egui::Button::new(title_rt)
                                                        .frame(false)
                                                        .min_size(egui::vec2(0.0, TAB_HEIGHT)),
                                                )
                                                .on_hover_text(tooltip);
                                            if tab_resp.clicked() {
                                                actions.push(PaneViewAction::FocusPane(side));
                                                actions.push(PaneViewAction::SwitchTab(side, idx));
                                            }
                                            if !is_locked && tab_resp.middle_clicked() {
                                                actions.push(PaneViewAction::FocusPane(side));
                                                actions.push(PaneViewAction::CloseTab(side, idx));
                                            }
                                            tab_resp.context_menu(|ui| {
                                                let locked_checked =
                                                    *lock_mode == TabLockMode::Locked;
                                                if ui
                                                    .checkbox(&mut locked_checked.clone(), crate::ui::i18n::t(ui.ctx(), "锁定标签", "Lock Tab"))
                                                    .clicked()
                                                {
                                                    let next = if locked_checked {
                                                        TabLockMode::Unlocked
                                                    } else {
                                                        TabLockMode::Locked
                                                    };
                                                    actions.push(PaneViewAction::SetTabLock(
                                                        side, idx, next,
                                                    ));
                                                    ui.close();
                                                }
                                                let allow_change_checked =
                                                    *lock_mode == TabLockMode::LockedAllowChange;
                                                if ui
                                                    .checkbox(
                                                        &mut allow_change_checked.clone(),
                                                        crate::ui::i18n::t(ui.ctx(), "锁定标签（允许目录变更）", "Lock Tab (Allow Dir Change)"),
                                                    )
                                                    .clicked()
                                                {
                                                    let next = if allow_change_checked {
                                                        TabLockMode::Unlocked
                                                    } else {
                                                        TabLockMode::LockedAllowChange
                                                    };
                                                    actions.push(PaneViewAction::SetTabLock(
                                                        side, idx, next,
                                                    ));
                                                    ui.close();
                                                }
                                                if *can_return_locked
                                                    && ui.button(crate::ui::i18n::t(ui.ctx(), "回到锁定目录", "Return to Locked Dir")).clicked()
                                                {
                                                    actions.push(PaneViewAction::ReturnToLockedDir(
                                                        side, idx,
                                                    ));
                                                    ui.close();
                                                }
                                                ui.separator();
                                                if ui.button(crate::ui::i18n::t(ui.ctx(), "新建标签页 (Cmd/Ctrl+T)", "New Tab (Cmd/Ctrl+T)")).clicked() {
                                                    actions.push(PaneViewAction::FocusPane(side));
                                                    actions.push(PaneViewAction::NewTab(side));
                                                    ui.close();
                                                }
                                                if ui
                                                    .add_enabled(
                                                        !is_locked,
                                                        egui::Button::new(crate::ui::i18n::t(ui.ctx(), "关闭标签页", "Close Tab")),
                                                    )
                                                    .clicked()
                                                {
                                                    actions.push(PaneViewAction::FocusPane(side));
                                                    actions.push(PaneViewAction::CloseTab(side, idx));
                                                    ui.close();
                                                }
                                            });
                                            if !is_locked {
                                                let tab_hover_id =
                                                    egui::Id::unique(("tab_hovered", side, idx));
                                                let was_hovered = ui
                                                    .ctx()
                                                    .data(|d| d.get_temp::<bool>(tab_hover_id))
                                                    .unwrap_or(false);
                                                let close_color = if selected || was_hovered {
                                                    text_color.gamma_multiply(0.85)
                                                } else {
                                                    egui::Color32::TRANSPARENT
                                                };
                                                let close_resp = ui
                                                    .add(
                                                        egui::Button::new(
                                                            icon_rich_text(Icon::X, 11.5)
                                                                .color(close_color),
                                                        )
                                                        .frame(false)
                                                        .min_size(egui::vec2(14.0, 14.0)),
                                                    )
                                                    .on_hover_text("Close tab (Cmd/Ctrl+W)");
                                                if close_resp.clicked() {
                                                    actions.push(PaneViewAction::FocusPane(side));
                                                    actions.push(PaneViewAction::CloseTab(side, idx));
                                                }
                                            }
                                        });
                                    });
                                let tab_rect = tab_frame.response.rect;
                                let is_hovered_now = tab_frame.response.hovered();
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(
                                        egui::Id::unique(("tab_hovered", side, idx)),
                                        is_hovered_now,
                                    );
                                });
                                if selected {
                                    active_tab_rect = Some(tab_rect);
                                } else if is_hovered_now {
                                    ui.painter().rect_filled(
                                        tab_rect,
                                        inactive_tab_corners,
                                        inactive_tab_hover_bg,
                                    );
                                }
                            }
                        });
                    });
                if let Some(r) = active_tab_rect {
                    let clipped = r.intersect(scroll_out.inner_rect);
                    active_tab_rect = if clipped.width() > 1.0 {
                        Some(clipped)
                    } else {
                        None
                    };
                }

                if ghost_icon_button(ui, cfg.theme_mode, Icon::Plus, 20.0, false, true)
                    .on_hover_text("New tab (Cmd/Ctrl+T)")
                    .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::NewTab(side));
                }
            });

            baseline_y_holder.set(tab_row_resp.response.rect.max.y);
            active_tab_rect_holder.set(active_tab_rect);
            ui.add_space(6.0);

            let tab = pane.active_tab_mut();

            // Top navigation & path bar
            crate::ui::centered_row(ui, 28.0, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    Icon::ArrowLeft,
                    COMPACT_ICON_BUTTON_SIZE,
                    false,
                    tab.can_go_back(),
                )
                .on_hover_text(crate::ui::i18n::t(
                    ui.ctx(),
                    "后退 (Alt+Left)",
                    "Back (Alt+Left)",
                ))
                .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::HistoryBack(side));
                }
                if ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    Icon::ArrowRight,
                    COMPACT_ICON_BUTTON_SIZE,
                    false,
                    tab.can_go_forward(),
                )
                .on_hover_text(crate::ui::i18n::t(
                    ui.ctx(),
                    "前进 (Alt+Right)",
                    "Forward (Alt+Right)",
                ))
                .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::HistoryForward(side));
                }
                if ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    Icon::CornerLeftUp,
                    COMPACT_ICON_BUTTON_SIZE,
                    false,
                    true,
                )
                .on_hover_text(crate::ui::i18n::t(
                    ui.ctx(),
                    "上级目录 (Backspace)",
                    "Parent directory (Backspace)",
                ))
                .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::GoParent(side));
                }
                if ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    Icon::RefreshCw,
                    COMPACT_ICON_BUTTON_SIZE,
                    false,
                    true,
                )
                .on_hover_text(crate::ui::i18n::t(
                    ui.ctx(),
                    "刷新 (Cmd/Ctrl+R)",
                    "Refresh (Cmd/Ctrl+R)",
                ))
                .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::Refresh(side));
                }
                let hidden_icon = if tab.show_hidden {
                    Icon::Eye
                } else {
                    Icon::EyeOff
                };
                if ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    hidden_icon,
                    COMPACT_ICON_BUTTON_SIZE,
                    tab.show_hidden,
                    true,
                )
                .on_hover_text(crate::ui::i18n::t(
                    ui.ctx(),
                    "显示/隐藏隐藏文件",
                    "Toggle hidden files (dotfiles)",
                ))
                .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::ToggleHidden(side));
                }

                // Per-pane view mode switcher (Details / List / LargeIcons / Cards)
                let view_icon = match tab.view_mode {
                    ViewMode::Details => Icon::Table,
                    ViewMode::List => Icon::List,
                    ViewMode::LargeIcons => Icon::LayoutGrid,
                    ViewMode::Cards => Icon::IdCard,
                };
                let ui_lang = crate::ui::i18n::current_language(ui.ctx());
                let view_mode_label = |m: ViewMode| match m {
                    ViewMode::Details => crate::ui::i18n::tr(ui_lang, "详细信息", "Details"),
                    ViewMode::List => crate::ui::i18n::tr(ui_lang, "列表", "List"),
                    ViewMode::LargeIcons => crate::ui::i18n::tr(ui_lang, "大图标", "Large Icons"),
                    ViewMode::Cards => crate::ui::i18n::tr(ui_lang, "卡片", "Cards"),
                };
                let view_btn = ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    view_icon,
                    COMPACT_ICON_BUTTON_SIZE,
                    tab.view_mode != ViewMode::Details,
                    true,
                )
                .on_hover_text(format!(
                    "{}: {}",
                    crate::ui::i18n::tr(ui_lang, "查看模式", "View Mode"),
                    view_mode_label(tab.view_mode)
                ));
                egui::Popup::menu(&view_btn).show(|ui| {
                    ui.set_min_width(126.0);
                    for mode in ViewMode::ALL {
                        let mode_icon = match mode {
                            ViewMode::Details => Icon::Table,
                            ViewMode::List => Icon::List,
                            ViewMode::LargeIcons => Icon::LayoutGrid,
                            ViewMode::Cards => Icon::IdCard,
                        };
                        let selected = tab.view_mode == mode;
                        let label = if selected {
                            format!("{}  ✓", view_mode_label(mode))
                        } else {
                            view_mode_label(mode).to_string()
                        };
                        if ui
                            .selectable_label(selected, icon_label_job(mode_icon, 14.0, &label, 12.5))
                            .clicked()
                        {
                            actions.push(PaneViewAction::FocusPane(side));
                            tab.view_mode = mode;
                            ui.close();
                        }
                    }
                });

                if tab.path_editing {
                    let mut output = crate::ui::centered_singleline(&mut tab.path_input)
                        .desired_width(ui.available_width())
                        .hint_text(crate::ui::i18n::t(
                            ui.ctx(),
                            "输入路径（支持 ~）...",
                            "Enter path (supports ~)...",
                        ))
                        .show(ui);

                    if tab.focus_path_requested {
                        output.response.request_focus();
                        let len = tab.path_input.chars().count();
                        output.state.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(0),
                            CCursor::new(len),
                        )));
                        output.state.store(ui.ctx(), output.response.id);
                        tab.focus_path_requested = false;
                    }
                    if output.response.gained_focus() {
                        actions.push(PaneViewAction::FocusPane(side));
                    }
                    if output.response.has_focus() {
                        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                        {
                            tab.path_editing = false;
                            tab.path_input = tab.current_path.to_string_lossy().into_owned();
                            ui.ctx().memory_mut(|m| m.surrender_focus(output.response.id));
                        } else if ui
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                        {
                            let raw = tab.path_input.clone();
                            tab.path_editing = false;
                            ui.ctx().memory_mut(|m| m.surrender_focus(output.response.id));
                            actions.push(PaneViewAction::NavigateToInput(side, raw));
                        }
                    } else if output.response.lost_focus() {
                        tab.path_editing = false;
                    }
                } else {
                    if ghost_icon_button(
                        ui,
                        cfg.theme_mode,
                        Icon::Pencil,
                        COMPACT_ICON_BUTTON_SIZE,
                        false,
                        true,
                    )
                    .on_hover_text(crate::ui::i18n::t(
                        ui.ctx(),
                        "编辑路径 (Cmd/Ctrl+L)",
                        "Edit path (Cmd/Ctrl+L)",
                    ))
                    .clicked()
                    {
                        actions.push(PaneViewAction::FocusPane(side));
                        tab.path_editing = true;
                        tab.focus_path_requested = true;
                        tab.path_input = tab.current_path.to_string_lossy().into_owned();
                    }

                    // Visual separator between left action buttons and breadcrumb container
                    ui.add_space(4.0);
                    let (div_rect, _) =
                        ui.allocate_exact_size(egui::vec2(1.0, 16.0), egui::Sense::hover());
                    if ui.is_rect_visible(div_rect) {
                        ui.painter().vline(
                            div_rect.center().x,
                            div_rect.y_range(),
                            egui::Stroke::new(1.0, pal.toolbar_divider),
                        );
                    }
                    ui.add_space(4.0);

                    let is_dark = cfg.theme_mode == ThemeMode::Dark;
                    let nav_bg = if is_dark {
                        egui::Color32::from_white_alpha(14)
                    } else {
                        egui::Color32::from_black_alpha(12)
                    };
                    let seg_hover_bg = if is_dark {
                        egui::Color32::from_white_alpha(26)
                    } else {
                        egui::Color32::from_black_alpha(18)
                    };

                    let nav_width = ui.available_width().max(40.0);
                    let (nav_rect, _) = ui.allocate_exact_size(
                        egui::vec2(nav_width, COMPACT_ICON_BUTTON_SIZE),
                        egui::Sense::hover(),
                    );
                    if ui.is_rect_visible(nav_rect) {
                        ui.painter().rect_filled(
                            nav_rect,
                            egui::CornerRadius::same(6),
                            nav_bg,
                        );
                        ui.painter().rect_stroke(
                            nav_rect,
                            egui::CornerRadius::same(6),
                            egui::Stroke::new(1.0, pal.toolbar_divider),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let inner_rect = nav_rect.shrink2(egui::vec2(8.0, 0.0));
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(inner_rect)
                            .layout(egui::Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().interact_size.y = 18.0;
                            if let Some(ref loc) = tab.archive_location {
                                ui.label(icon_colored(
                                    Icon::FileArchive,
                                    15.0,
                                    pal.archive_color,
                                ));
                                let label = if loc.inner_dir.is_empty() {
                                    format!("{}::/", loc.archive_path.display())
                                } else {
                                    format!(
                                        "{}::/{}",
                                        loc.archive_path.display(),
                                        loc.inner_dir
                                    )
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(label).strong()).truncate(),
                                );
                            } else {
                                let segments = split_breadcrumb_segments(&tab.current_path);
                                let last_idx = segments.len().saturating_sub(1);
                                egui::ScrollArea::horizontal()
                                    .id_salt(("breadcrumb", side, tab.id))
                                    .max_height(COMPACT_ICON_BUTTON_SIZE)
                                    .scroll_bar_visibility(
                                        egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                    )
                                    .stick_to_right(true)
                                    .show(ui, |ui| {
                                        let s = ui.style_mut();
                                        s.spacing.item_spacing.x = 2.0;
                                        s.spacing.interact_size.y = 18.0;
                                        s.spacing.button_padding = egui::vec2(6.0, 0.0);
                                        s.visuals.widgets.inactive.weak_bg_fill =
                                            egui::Color32::TRANSPARENT;
                                        s.visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
                                        s.visuals.widgets.inactive.corner_radius =
                                            egui::CornerRadius::same(4);
                                        s.visuals.widgets.inactive.expansion = 0.0;
                                        s.visuals.widgets.hovered.weak_bg_fill = seg_hover_bg;
                                        s.visuals.widgets.hovered.bg_stroke =
                                            egui::Stroke::new(1.0, pal.accent_border);
                                        s.visuals.widgets.hovered.corner_radius =
                                            egui::CornerRadius::same(4);
                                        s.visuals.widgets.hovered.expansion = 0.0;
                                        s.visuals.widgets.active.weak_bg_fill = seg_hover_bg;
                                        s.visuals.widgets.active.bg_stroke =
                                            egui::Stroke::new(1.0, pal.accent_border);
                                        s.visuals.widgets.active.corner_radius =
                                            egui::CornerRadius::same(4);
                                        s.visuals.widgets.active.expansion = 0.0;

                                        ui.allocate_ui_with_layout(
                                            egui::vec2(
                                                ui.available_width(),
                                                COMPACT_ICON_BUTTON_SIZE,
                                            ),
                                            egui::Layout::left_to_right(Align::Center),
                                            |ui| {
                                                let seg_font = egui::FontId::proportional(12.0);
                                                let pad_x = 4.0;
                                                for (idx, seg) in segments.iter().enumerate() {
                                                    if idx > 0 {
                                                        let chev_galley = ui.painter().layout_no_wrap(
                                                            Icon::ChevronRight.unicode().to_string(),
                                                            egui::FontId::new(
                                                                11.0,
                                                                crate::ui::icons::lucide_family(),
                                                            ),
                                                            pal.text_secondary.gamma_multiply(0.75),
                                                        );
                                                        let (chev_rect, _) = ui.allocate_exact_size(
                                                            egui::vec2(
                                                                chev_galley.size().x,
                                                                COMPACT_ICON_BUTTON_SIZE,
                                                            ),
                                                            egui::Sense::hover(),
                                                        );
                                                        if ui.is_rect_visible(chev_rect) {
                                                            let cy = if chev_galley
                                                                .mesh_bounds
                                                                .is_positive()
                                                            {
                                                                chev_galley.mesh_bounds.center().y
                                                            } else {
                                                                chev_galley.size().y * 0.5
                                                            };
                                                            ui.painter().galley(
                                                                egui::pos2(
                                                                    chev_rect.left(),
                                                                    chev_rect.center().y - cy,
                                                                ),
                                                                chev_galley,
                                                                pal.text_secondary
                                                                    .gamma_multiply(0.75),
                                                            );
                                                        }
                                                    }
                                                    let is_current = idx == last_idx;
                                                    let seg_fg = if is_current {
                                                        pal.text_primary
                                                    } else {
                                                        pal.text_secondary
                                                    };
                                                    let text_galley = ui.painter().layout_no_wrap(
                                                        seg.label.clone(),
                                                        seg_font.clone(),
                                                        seg_fg,
                                                    );
                                                    let btn_w =
                                                        (text_galley.size().x + pad_x * 2.0).ceil();
                                                    let (btn_rect, resp) = ui.allocate_exact_size(
                                                        egui::vec2(btn_w, 20.0),
                                                        egui::Sense::click(),
                                                    );
                                                    if ui.is_rect_visible(btn_rect) {
                                                        if resp.hovered() {
                                                            ui.painter().rect(
                                                                btn_rect,
                                                                egui::CornerRadius::same(4),
                                                                seg_hover_bg,
                                                                egui::Stroke::new(
                                                                    1.0,
                                                                    pal.accent_border,
                                                                ),
                                                                egui::StrokeKind::Inside,
                                                            );
                                                        }
                                                        let text_cy =
                                                            crate::ui::icons::text_optical_center_y(
                                                                ui,
                                                                seg_font.clone(),
                                                                &seg.label,
                                                            );
                                                        let text_pos = egui::pos2(
                                                            btn_rect.left() + pad_x,
                                                            btn_rect.center().y - text_cy,
                                                        );
                                                        ui.painter().galley(
                                                            text_pos,
                                                            text_galley.clone(),
                                                            seg_fg,
                                                        );
                                                        if is_current {
                                                            ui.painter().galley(
                                                                text_pos + egui::vec2(0.4, 0.0),
                                                                text_galley,
                                                                seg_fg.gamma_multiply(0.55),
                                                            );
                                                        }
                                                    }
                                                    let resp = resp
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .on_hover_text(
                                                            seg.full_path
                                                                .to_string_lossy()
                                                                .as_ref(),
                                                        );
                                                    if resp.clicked() {
                                                        actions
                                                            .push(PaneViewAction::FocusPane(side));
                                                        if is_current {
                                                            actions.push(PaneViewAction::Refresh(
                                                                side,
                                                            ));
                                                        } else {
                                                            actions.push(
                                                                PaneViewAction::NavigateTo(
                                                                    side,
                                                                    seg.full_path.clone(),
                                                                ),
                                                            );
                                                        }
                                                    }
                                                }
                                            },
                                        );
                                    });
                            }
                        },
                    );
                }
            });

            // Thin horizontal disk occupancy bar directly below the path bar
            render_disk_usage_bar(
                ui,
                tab.disk_space,
                &DiskUsageBarStyle {
                    id_salt: (side, tab.id),
                    is_loading: tab.is_loading,
                    is_active,
                    theme_mode: cfg.theme_mode,
                    pal: &pal,
                },
            );

            // Quick Filter bar (when open or non-empty)
            if tab.filter_open || !tab.filter_text.is_empty() {
                ui.add_space(2.0);
                crate::ui::centered_row(ui, 28.0, |ui| {
                    ui.label("Filter:");
                    let filter_resp = ui.add(
                        crate::ui::centered_singleline(&mut tab.filter_text)
                            .desired_width((ui.available_width() - 28.0).max(80.0))
                            .hint_text("Type to filter (Enter/Down: list, Esc: clear/close)"),
                    );

                    if tab.focus_filter_requested {
                        filter_resp.request_focus();
                        tab.focus_filter_requested = false;
                    }
                    if filter_resp.gained_focus() {
                        actions.push(PaneViewAction::FocusPane(side));
                    }
                    if filter_resp.changed() {
                        tab.rebuild_visible_indices();
                        tab.clamp_cursor();
                        tab.scroll_to_cursor = true;
                    }
                    if filter_resp.has_focus() {
                        if ui.input_mut(|i| {
                            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                                || i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                        }) {
                            ui.ctx().memory_mut(|m| m.surrender_focus(filter_resp.id));
                        } else if ui.input_mut(|i| {
                            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                        }) {
                            if !tab.filter_text.is_empty() {
                                tab.clear_filter();
                            } else {
                                tab.filter_open = false;
                                ui.ctx().memory_mut(|m| m.surrender_focus(filter_resp.id));
                            }
                        }
                    }

                    if ghost_icon_button(
                        ui,
                        cfg.theme_mode,
                        Icon::X,
                        COMPACT_ICON_BUTTON_SIZE,
                        false,
                        true,
                    )
                    .on_hover_text("Clear & close filter")
                    .clicked()
                    {
                        tab.clear_filter();
                        tab.filter_open = false;
                    }
                });
            }

            ui.add_space(2.0);

            // Reserve exact space for the separator and bottom status footer so the pane
            // frame never overflows downward over the central status bar.
            let footer_height = 22.0;
            let spacing_y = ui.spacing().item_spacing.y;
            let footer_total_height = 1.0 + spacing_y + footer_height + spacing_y;
            let table_height = (ui.available_height() - footer_total_height).max(40.0);

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), table_height),
                egui::Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(Vec2::new(ui.available_width(), table_height));
                    ui.set_max_height(table_height);
                    if !is_active {
                        ui.visuals_mut().selection.bg_fill = pal.inactive_selection_fill;
                        ui.visuals_mut().selection.stroke = Stroke::NONE;
                    }
                    let font_size = cfg.file_list_font_size.clamp(11.0, 24.0);
                    let icon_size = (font_size + 2.5).clamp(13.0, 26.0);
                    let row_height =
                        clamp_row_height((font_size + 12.0).max(DEFAULT_TABLE_ROW_HEIGHT));
                    ui.spacing_mut().interact_size.y = row_height;
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let row_count = tab.visible_len();
                    let header_height = 24.0;
                    // Account for egui_extras TableBuilder's internal vertical padding per row
                    // so filler rows never exceed the viewport or trigger a spurious scrollbar.
                    let body_height = (table_height - header_height - 24.0).max(0.0);
                    let row_stride = row_height + 4.0;
                    let visible_capacity = (body_height / row_stride).floor().max(0.0) as usize;
                    let needs_vscroll = row_count > visible_capacity;
                    let total_rows = row_count.max(visible_capacity);
                    let scroll_to = if tab.scroll_to_cursor {
                        tab.scroll_to_cursor = false;
                        Some(tab.cursor_index)
                    } else {
                        None
                    };

                    let (click_cmd, click_shift) =
                        ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                    if tab.view_mode != ViewMode::Details {
                        let alt_drag_start = render_alt_view_mode(
                            ui,
                            side,
                            tab,
                            is_active,
                            opp_in_archive,
                            modal_open,
                            tab.archive_location.is_some(),
                            &pal,
                            font_size,
                            scroll_to,
                            click_cmd,
                            click_shift,
                            pointer_pos,
                            primary_pressed,
                            cfg.drag_drop,
                            cfg.thumbnails,
                            &mut hovered_folder_drop,
                            &mut actions,
                        );
                        if let Some((drag_row_idx, press_pos, visible_row_centers)) = alt_drag_start
                            && let Some(pressed_entry) = tab.visible_entry(drag_row_idx)
                            && pressed_entry.name != ".."
                        {
                            let items = if tab.selected_paths.contains(&pressed_entry.path) {
                                let mut list = Vec::new();
                                let mut seen = std::collections::HashSet::new();
                                for (path, name, is_dir, center) in &visible_row_centers {
                                    if tab.selected_paths.contains(path)
                                        && seen.insert(path.clone())
                                    {
                                        list.push(DragItemPreview {
                                            path: path.clone(),
                                            name: name.clone(),
                                            is_dir: *is_dir,
                                            origin_pos: *center,
                                        });
                                    }
                                }
                                for entry in &tab.entries {
                                    if entry.name != ".."
                                        && tab.selected_paths.contains(&entry.path)
                                        && seen.insert(entry.path.clone())
                                    {
                                        list.push(DragItemPreview {
                                            path: entry.path.clone(),
                                            name: format_entry_name(entry),
                                            is_dir: entry.is_dir,
                                            origin_pos: press_pos,
                                        });
                                    }
                                }
                                list
                            } else {
                                let origin = visible_row_centers
                                    .iter()
                                    .find(|(p, _, _, _)| p == &pressed_entry.path)
                                    .map_or(press_pos, |(_, _, _, c)| *c);
                                vec![DragItemPreview {
                                    path: pressed_entry.path.clone(),
                                    name: format_entry_name(pressed_entry),
                                    is_dir: pressed_entry.is_dir,
                                    origin_pos: origin,
                                }]
                            };
                            if !items.is_empty() {
                                actions.push(PaneViewAction::BeginDragCandidate {
                                    side,
                                    tab_id: tab.id,
                                    source_dir: tab.current_path.clone(),
                                    press_pos,
                                    items,
                                });
                            }
                        }
                        return;
                    }
                    ui.visuals_mut().faint_bg_color = pal.zebra_bg;
                    ui.visuals_mut().table.stripe_fill = Some(pal.zebra_bg);
                    let table_width_key = ui.available_width().round() as i32;
                    let mut table = TableBuilder::new(ui)
                        .id_salt((
                            "file_table",
                            side,
                            tab.id,
                            cfg.column_reset_epoch,
                            table_width_key,
                        ))
                        .striped(true)
                        .resizable(true)
                        .vscroll(true)
                        .scroll_bar_visibility(if needs_vscroll {
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
                        } else {
                            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                        })
                        .sense(Sense::click_and_drag())
                        .cell_layout(egui::Layout::left_to_right(Align::Center))
                        .column(Column::remainder().at_least(120.0))
                        .column(Column::exact(56.0).resizable(false))
                        .column(Column::initial(column_widths.size).at_least(50.0))
                        .column(Column::initial(column_widths.modified).at_least(80.0))
                        .min_scrolled_height(0.0);

                    if !needs_vscroll {
                        table = table.vertical_scroll_offset(0.0);
                    } else if let Some(row_idx) = scroll_to
                        && row_count > 0
                    {
                        table = table.scroll_to_row(row_idx.min(row_count - 1), None);
                    }

                    let sort_order = tab.sort_order;
                    let cursor_index = tab.cursor_index;
                    let in_archive = tab.archive_location.is_some();
                    let mut pending_context_row: Option<usize> = None;
                    let mut pending_drag_row: Option<(usize, [f32; 2])> = None;
                    let mut visible_row_centers: Vec<(PathBuf, String, bool, [f32; 2])> =
                        Vec::new();

                    table
                        .header(header_height, |mut header| {
                            header.col(|ui| {
                                if sort_header_button(ui, "Name", SortColumn::Name, sort_order) {
                                    actions.push(PaneViewAction::FocusPane(side));
                                    actions.push(PaneViewAction::ChangeSort(side, SortColumn::Name));
                                }
                            });
                            header.col(|ui| {
                                if sort_header_button(
                                    ui,
                                    "Ext",
                                    SortColumn::Extension,
                                    sort_order,
                                ) {
                                    actions.push(PaneViewAction::FocusPane(side));
                                    actions.push(PaneViewAction::ChangeSort(
                                        side,
                                        SortColumn::Extension,
                                    ));
                                }
                            });
                            header.col(|ui| {
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    if sort_header_button(ui, "Size", SortColumn::Size, sort_order) {
                                        actions.push(PaneViewAction::FocusPane(side));
                                        actions
                                            .push(PaneViewAction::ChangeSort(side, SortColumn::Size));
                                    }
                                });
                            });
                            header.col(|ui| {
                                if sort_header_button(
                                    ui,
                                    "Modified",
                                    SortColumn::Modified,
                                    sort_order,
                                ) {
                                    actions.push(PaneViewAction::FocusPane(side));
                                    actions.push(PaneViewAction::ChangeSort(
                                        side,
                                        SortColumn::Modified,
                                    ));
                                }
                            });
                        })
                        .body(|body| {
                            body.rows(row_height, total_rows, |mut row| {
                                let row_idx = row.index();
                                let is_cursor = row_idx == cursor_index;

                                let Some(entry) = tab.visible_entry(row_idx) else {
                                    // Never highlight empty filler rows on mouse hover.
                                    row.set_hovered(false);
                                    row.col(|_| {});
                                    row.col(|_| {});
                                    row.col(|_| {});
                                    row.col(|_| {});
                                    if row.response().clicked() {
                                        actions.push(PaneViewAction::FocusPane(side));
                                    }
                                    return;
                                };
                                let is_selected = tab.selected_paths.contains(&entry.path);
                                let visual_state = classify_row_state(is_cursor, is_selected);
                                row.set_selected(!matches!(visual_state, RowVisualState::Normal));

                                let entry_name = format_entry_name(entry);
                                let entry_ext = entry_extension(entry);
                                let entry_size = format_entry_size(entry);
                                let entry_modified = format_modified(entry.modified);
                                let text_color = if entry.metadata_error.is_some() {
                                    pal.error_color
                                } else if matches!(
                                    visual_state,
                                    RowVisualState::SelectedOnly
                                        | RowVisualState::CursorAndSelected
                                ) {
                                    pal.selected_text
                                } else if entry.is_dir {
                                    pal.dir_color
                                } else if is_supported_archive(&entry.path) {
                                    pal.archive_color
                                } else {
                                    pal.file_color
                                };

                                let is_parent = entry.name == "..";

                                let item_icon = entry_icon(entry);
                                let item_icon_color = if matches!(
                                    visual_state,
                                    RowVisualState::SelectedOnly
                                        | RowVisualState::CursorAndSelected
                                ) {
                                    text_color
                                } else {
                                    crate::ui::icons::entry_icon_color(
                                        entry,
                                        cfg.theme_mode,
                                        text_color,
                                    )
                                };
                                let mut name_cell_rect = egui::Rect::NOTHING;
                                let editing_this_row = inline_rename.as_ref().is_some_and(|r| {
                                    r.pane == side && r.tab_id == tab.id && r.from == entry.path
                                });

                                row.col(|ui| {
                                    name_cell_rect = ui.max_rect();
                                    centered_cell(
                                        ui,
                                        egui::Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(icon_colored(
                                                    item_icon,
                                                    icon_size,
                                                    item_icon_color,
                                                ))
                                                .selectable(false),
                                            );
                                            if editing_this_row
                                                && let Some(rename) = inline_rename.as_mut()
                                            {
                                                let mut output = crate::ui::centered_singleline(
                                                    &mut rename.input,
                                                )
                                                .desired_width((ui.available_width() - 4.0).max(60.0))
                                                .show(ui);
                                                if rename.just_opened {
                                                    output.response.request_focus();
                                                    let end_chars = initial_selection_char_len(
                                                        &rename.input,
                                                        rename.is_dir,
                                                    );
                                                    output.state.cursor.set_char_range(Some(
                                                        CCursorRange::two(
                                                            CCursor::new(0),
                                                            CCursor::new(end_chars),
                                                        ),
                                                    ));
                                                    output.state.store(ui.ctx(), output.response.id);
                                                    rename.just_opened = false;
                                                } else if ui
                                                    .input(|i| i.key_pressed(egui::Key::Escape))
                                                {
                                                    actions.push(PaneViewAction::CancelInlineRename);
                                                } else if ui
                                                    .input(|i| i.key_pressed(egui::Key::Enter))
                                                    || output.response.lost_focus()
                                                {
                                                    actions.push(PaneViewAction::CommitInlineRename);
                                                }
                                            } else {
                                                let mut rt = RichText::new(&entry_name)
                                                    .size(font_size)
                                                    .color(text_color);
                                                if entry.is_dir {
                                                    rt = rt.strong();
                                                }
                                                ui.add(
                                                    egui::Label::new(rt)
                                                        .truncate()
                                                        .selectable(false),
                                                );
                                            }
                                        },
                                    );
                                });

                                row.col(|ui| {
                                    centered_cell(
                                        ui,
                                        egui::Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(entry_ext)
                                                        .size(font_size)
                                                        .color(text_color),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        },
                                    );
                                });

                                row.col(|ui| {
                                    centered_cell(
                                        ui,
                                        egui::Layout::right_to_left(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&entry_size)
                                                        .font(egui::FontId::monospace(
                                                            (font_size - 0.5).max(10.0),
                                                        ))
                                                        .color(text_color),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        },
                                    );
                                });

                                row.col(|ui| {
                                    centered_cell(
                                        ui,
                                        egui::Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&entry_modified)
                                                        .font(egui::FontId::monospace(
                                                            (font_size - 0.5).max(10.0),
                                                        ))
                                                        .color(text_color),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        },
                                    );
                                });

                                let row_resp = row.response();
                                let row_center =
                                    [row_resp.rect.center().x, row_resp.rect.center().y];
                                if !is_parent {
                                    visible_row_centers.push((
                                        entry.path.clone(),
                                        entry_name.clone(),
                                        entry.is_dir,
                                        row_center,
                                    ));
                                }

                                if !modal_open
                                    && !in_archive
                                    && !is_parent
                                    && cfg.drag_drop.is_none()
                                    && !click_cmd
                                    && !click_shift
                                    && primary_pressed
                                    && row_resp.hovered()
                                {
                                    let p = pointer_pos.map_or(row_center, |pos| [pos.x, pos.y]);
                                    pending_drag_row = Some((row_idx, p));
                                }

                                if let Some(drag) = cfg.drag_drop
                                    && drag.active
                                    && entry.is_dir
                                    && !is_parent
                                    && !in_archive
                                    && pointer_pos.is_some_and(|p| row_resp.rect.contains(p))
                                    && is_valid_drop_target(&drag.items, &entry.path)
                                {
                                    hovered_folder_drop = Some((
                                        row_resp.rect,
                                        entry.path.clone(),
                                        entry_name.clone(),
                                    ));
                                }

                                if row_resp.clicked() {
                                    if is_active
                                        && !modal_open
                                        && !in_archive
                                        && !is_parent
                                        && !click_cmd
                                        && !click_shift
                                        && !editing_this_row
                                    {
                                        let already_focused = (tab.selected_paths.len() == 1
                                            && tab.selected_paths.contains(&entry.path))
                                            || (tab.selected_paths.is_empty()
                                                && tab.cursor_index == row_idx);
                                        let clicked_name = pointer_pos
                                            .is_some_and(|p| name_cell_rect.contains(p));
                                        if already_focused && clicked_name {
                                            actions.push(PaneViewAction::ScheduleInlineRename {
                                                side,
                                                tab_id: tab.id,
                                                from: entry.path.clone(),
                                                is_dir: entry.is_dir,
                                                name: entry.name.clone(),
                                            });
                                        } else {
                                            actions.push(PaneViewAction::CancelInlineRename);
                                        }
                                    } else if !editing_this_row {
                                        actions.push(PaneViewAction::CancelInlineRename);
                                    }
                                    actions.push(PaneViewAction::FocusPane(side));
                                    actions.push(PaneViewAction::SelectRow {
                                        side,
                                        row: row_idx,
                                        cmd_or_ctrl: click_cmd,
                                        shift: click_shift,
                                    });
                                }
                                if row_resp.double_clicked() {
                                    actions.push(PaneViewAction::CancelInlineRename);
                                    actions.push(PaneViewAction::FocusPane(side));
                                    actions.push(PaneViewAction::OpenRow(side, row_idx));
                                }
                                if !modal_open && row_resp.secondary_clicked() {
                                    actions.push(PaneViewAction::FocusPane(side));
                                    pending_context_row = Some(row_idx);
                                }

                                if !modal_open {
                                    let open_icon = if entry.is_dir {
                                        Icon::FolderOpen
                                    } else {
                                        Icon::ExternalLink
                                    };
                                    row_resp.context_menu(|ui| {
                                        ui.spacing_mut().item_spacing.y = 6.0;
                                        ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                                        if is_parent {
                                            context_menu_action(
                                                ui,
                                                tab,
                                                opp_in_archive,
                                                AppAction::GoParent,
                                                crate::ui::i18n::t(ui.ctx(), "返回上级目录 (Backspace)", "Parent Directory (Backspace)"),
                                                side,
                                                &mut actions,
                                            );
                                            context_menu_action(
                                                ui,
                                                tab,
                                                opp_in_archive,
                                                AppAction::Refresh,
                                                crate::ui::i18n::t(ui.ctx(), "刷新当前目录 (Cmd/Ctrl+R)", "Refresh (Cmd/Ctrl+R)"),
                                                side,
                                                &mut actions,
                                            );
                                            return;
                                        }

                                        if ui
                                            .button(icon_label_job(
                                                open_icon,
                                                16.0,
                                                crate::ui::i18n::t(ui.ctx(), "打开 (Enter)", "Open (Enter)"),
                                                13.5,
                                            ))
                                            .clicked()
                                        {
                                            actions.push(PaneViewAction::FocusPane(side));
                                            actions.push(PaneViewAction::OpenRow(side, row_idx));
                                            ui.close();
                                        }
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::OpenExternal,
                                            crate::ui::i18n::t(ui.ctx(), "查看 (系统默认程序) (F4)", "Open with Default App (F4)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::QuickView,
                                            crate::ui::i18n::t(ui.ctx(), "预览窗口 (F3 / Ctrl+Q)", "Preview (F3 / Ctrl+Q)"),
                                            side,
                                            &mut actions,
                                        );
                                        ui.separator();
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::CopyOrExtract,
                                            if in_archive {
                                                crate::ui::i18n::t(ui.ctx(), "提取到另一栏 (F5)", "Extract to Opposite Pane (F5)")
                                            } else {
                                                crate::ui::i18n::t(ui.ctx(), "复制到另一栏 (F5)", "Copy to Opposite Pane (F5)")
                                            },
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::Move,
                                            crate::ui::i18n::t(ui.ctx(), "移动到另一栏 (F6)", "Move to Opposite Pane (F6)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::Rename,
                                            crate::ui::i18n::t(ui.ctx(), "重命名 (F2)", "Rename (F2)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::MultiRename,
                                            crate::ui::i18n::t(ui.ctx(), "正则批量重命名 (Cmd/Ctrl+M)", "Multi-Rename (Cmd/Ctrl+M)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::TrashDelete,
                                            crate::ui::i18n::t(ui.ctx(), "移入系统回收站 (F8 / Delete)", "Move to Trash (F8 / Delete)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::PermanentDelete,
                                            crate::ui::i18n::t(ui.ctx(), "永久删除 (Shift+Delete)...", "Delete Permanently (Shift+Delete)..."),
                                            side,
                                            &mut actions,
                                        );
                                        ui.separator();
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::CreateFile,
                                            crate::ui::i18n::t(ui.ctx(), "新建空白文件 (Shift+F4)...", "New Empty File (Shift+F4)..."),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::ClipboardCopyFiles,
                                            crate::ui::i18n::t(ui.ctx(), "复制文件 (Cmd/Ctrl+C)", "Copy File (Cmd/Ctrl+C)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::ClipboardCutFiles,
                                            crate::ui::i18n::t(ui.ctx(), "剪切文件 (Cmd/Ctrl+X)", "Cut File (Cmd/Ctrl+X)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::ClipboardPasteFiles,
                                            crate::ui::i18n::t(ui.ctx(), "粘贴文件到此处 (Cmd/Ctrl+V)", "Paste Here (Cmd/Ctrl+V)"),
                                            side,
                                            &mut actions,
                                        );
                                        ui.separator();
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::CopySelectedPathsToClipboard,
                                            crate::ui::i18n::t(ui.ctx(), "复制路径", "Copy Path"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::CreateArchive,
                                            crate::ui::i18n::t(ui.ctx(), "打包压缩 (Alt+F5)...", "Create Archive (Alt+F5)..."),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::CalculateDirSizes,
                                            crate::ui::i18n::t(ui.ctx(), "计算文件夹大小", "Calculate Folder Sizes"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::OpenTerminal,
                                            crate::ui::i18n::t(ui.ctx(), "在终端中打开 (F9)", "Open in Terminal (F9)"),
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::OpenProperties,
                                            crate::ui::i18n::t(ui.ctx(), "属性 (Alt+Enter)", "Properties (Alt+Enter)"),
                                            side,
                                            &mut actions,
                                        );
                                    });
                                }
                            });
                        });

                    if let Some(ctx_row) = pending_context_row {
                        tab.prepare_context_menu(ctx_row);
                    }
                    if let Some((drag_row_idx, press_pos)) = pending_drag_row
                        && let Some(pressed_entry) = tab.visible_entry(drag_row_idx)
                        && pressed_entry.name != ".."
                    {
                        let items = if tab.selected_paths.contains(&pressed_entry.path) {
                            let mut list = Vec::new();
                            let mut seen = std::collections::HashSet::new();
                            for (path, name, is_dir, center) in &visible_row_centers {
                                if tab.selected_paths.contains(path) && seen.insert(path.clone()) {
                                    list.push(DragItemPreview {
                                        path: path.clone(),
                                        name: name.clone(),
                                        is_dir: *is_dir,
                                        origin_pos: *center,
                                    });
                                }
                            }
                            for entry in &tab.entries {
                                if entry.name != ".."
                                    && tab.selected_paths.contains(&entry.path)
                                    && seen.insert(entry.path.clone())
                                {
                                    list.push(DragItemPreview {
                                        path: entry.path.clone(),
                                        name: format_entry_name(entry),
                                        is_dir: entry.is_dir,
                                        origin_pos: press_pos,
                                    });
                                }
                            }
                            list
                        } else {
                            let origin = visible_row_centers
                                .iter()
                                .find(|(p, _, _, _)| p == &pressed_entry.path)
                                .map(|(_, _, _, c)| *c)
                                .unwrap_or(press_pos);
                            vec![DragItemPreview {
                                path: pressed_entry.path.clone(),
                                name: format_entry_name(pressed_entry),
                                is_dir: pressed_entry.is_dir,
                                origin_pos: origin,
                            }]
                        };
                        if !items.is_empty() {
                            actions.push(PaneViewAction::BeginDragCandidate {
                                side,
                                tab_id: tab.id,
                                source_dir: tab.current_path.clone(),
                                press_pos,
                                items,
                            });
                        }
                    }
                },
            );

            let (footer_sep_rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            if ui.is_rect_visible(footer_sep_rect) {
                ui.painter().hline(
                    footer_sep_rect.x_range(),
                    footer_sep_rect.center().y,
                    egui::Stroke::new(1.0, pal.toolbar_divider),
                );
            }

            // Status footer
            let (visible_count, visible_bytes) = tab.visible_stats();
            let (selected_count, selected_bytes) = tab.selection_stats();
            crate::ui::centered_row(ui, footer_height, |ui| {
                let status_text = if let Some(err) = &tab.error {
                    RichText::new(err).color(pal.error_color)
                } else if tab.is_loading {
                    RichText::new("Loading...")
                } else {
                    let unit = if visible_count == 1 { "item" } else { "items" };
                    let base = format!("{visible_count} {unit} ({})", format_bytes(visible_bytes));
                    if selected_count > 0 {
                        RichText::new(format!(
                            "{base} | {selected_count} selected ({})",
                            format_bytes(selected_bytes)
                        ))
                    } else {
                        RichText::new(base)
                    }
                };
                if let Some(space) = tab.disk_space {
                    let right_text = format!(
                        "{}: {}",
                        crate::ui::i18n::t(ui.ctx(), "磁盘可用", "Free"),
                        format_bytes(space.available_bytes)
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(right_text)
                                .size(12.0)
                                .color(pal.text_secondary),
                        );
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(status_text).truncate());
                        });
                    });
                } else {
                    ui.add(egui::Label::new(status_text).truncate());
                }
            });
        });

    let pane_rect = frame_resp.response.rect;
    let baseline_y = baseline_y_holder.get().max(pane_rect.top());
    let body_rect = egui::Rect::from_min_max(egui::pos2(pane_rect.left(), baseline_y), pane_rect.max);
    let active_tab_rect = active_tab_rect_holder.get();
    let flush_left = active_tab_rect.is_some_and(|t| t.min.x - body_rect.min.x < 4.0);
    let flush_right = active_tab_rect.is_some_and(|t| body_rect.max.x - t.max.x < 4.0);
    let body_corners = egui::CornerRadius {
        nw: if flush_left { 0 } else { 6 },
        ne: if flush_right { 0 } else { 6 },
        sw: 6,
        se: 6,
    };
    if let Some(slot) = body_bg_slot_holder.get() {
        ui.painter().set(
            slot,
            egui::Shape::Rect(egui::epaint::RectShape::filled(
                body_rect,
                body_corners,
                pane_fill,
            )),
        );
    }
    // Draw single continuous contour tracing along the active tab and pane body
    let contour_stroke = Stroke::new(border_width, border_color);
    let inset = border_width * 0.5;
    let contour_body = body_rect.shrink(inset);
    let contour_tab = active_tab_rect.map(|t| {
        let clamped_l = t.min.x.max(contour_body.min.x);
        let clamped_r = t.max.x.min(contour_body.max.x);
        egui::Rect::from_min_max(
            egui::pos2(clamped_l, t.min.y + inset),
            egui::pos2(clamped_r, contour_body.min.y),
        )
    });
    if let Some(tab) = contour_tab
        && tab.width() > 2.0
    {
        ui.painter().hline(
            (tab.min.x + 1.0)..=(tab.max.x - 1.0),
            baseline_y,
            Stroke::new(2.0, pane_fill),
        );
    }
    let contour_pts = build_folder_tab_contour(contour_body, contour_tab, 5.0);
    ui.painter().add(egui::Shape::Path(
        egui::epaint::PathShape::closed_line(contour_pts, contour_stroke),
    ));

    if let Some((folder_rect, dir, folder_name)) = hovered_folder_drop {
        let painter = ui.painter();
        painter.rect_filled(
            folder_rect,
            egui::CornerRadius::same(4),
            pal.accent_selection_fill.gamma_multiply(0.55),
        );
        painter.rect_stroke(
            folder_rect,
            egui::CornerRadius::same(4),
            Stroke::new(1.5, pal.accent_border),
            egui::StrokeKind::Inside,
        );
        actions.push(PaneViewAction::SetDropHover(DropTarget {
            pane: side,
            dir,
            folder_name: Some(folder_name),
        }));
    } else if let Some(drag) = cfg.drag_drop
        && drag.active
        && side != drag.source_pane
        && pane.active_tab().archive_location.is_none()
        && pointer_pos.is_some_and(|p| body_rect.contains(p))
        && is_valid_drop_target(&drag.items, &pane.active_tab().current_path)
    {
        let r = body_rect;
        let painter = ui.painter();
        painter.rect_filled(
            r,
            body_corners,
            pal.accent_primary.gamma_multiply(0.06),
        );
        painter.rect_stroke(
            r,
            body_corners,
            Stroke::new(2.0, pal.accent_primary),
            egui::StrokeKind::Inside,
        );
        let hint_galley = painter.layout_no_wrap(
            crate::ui::i18n::t(ui.ctx(), "释放以复制或移动到当前目录", "Drop to copy or move here").to_string(),
            egui::FontId::proportional(12.0),
            pal.accent_on_primary,
        );
        let badge_size = hint_galley.size() + egui::vec2(20.0, 10.0);
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(r.center().x, r.bottom() - 26.0),
            badge_size,
        );
        painter.rect_filled(badge_rect, egui::CornerRadius::same(12), pal.accent_primary);
        painter.galley(
            badge_rect.center() - hint_galley.size() * 0.5,
            hint_galley,
            pal.accent_on_primary,
        );
        actions.push(PaneViewAction::SetDropHover(DropTarget {
            pane: side,
            dir: pane.active_tab().current_path.clone(),
            folder_name: None,
        }));
    }

    actions
}

fn push_quarter_arc(
    pts: &mut Vec<egui::Pos2>,
    center: egui::Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
) {
    const SEGMENTS: usize = 5;
    for i in 0..=SEGMENTS {
        let t = i as f32 / SEGMENTS as f32;
        let angle = start_angle + (end_angle - start_angle) * t;
        pts.push(egui::pos2(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        ));
    }
}

/// Builds a single closed clockwise contour tracing along `body` and rising around `active_tab`.
fn build_folder_tab_contour(
    body: egui::Rect,
    active_tab: Option<egui::Rect>,
    radius: f32,
) -> Vec<egui::Pos2> {
    let mut pts = Vec::with_capacity(40);
    let bx0 = body.min.x;
    let bx1 = body.max.x;
    let by0 = body.min.y;
    let by1 = body.max.y;
    let r = radius
        .min((bx1 - bx0) * 0.25)
        .min((by1 - by0) * 0.25)
        .max(0.0);
    let frac_pi_2 = std::f32::consts::FRAC_PI_2;
    let pi = std::f32::consts::PI;

    if let Some(tab) = active_tab
        && tab.width() > 2.0
    {
        let tx0 = tab.min.x.max(bx0);
        let tx1 = tab.max.x.min(bx1);
        let ty0 = tab.min.y;
        let tab_r = radius
            .min((tx1 - tx0) * 0.25)
            .min((by0 - ty0) * 0.5)
            .max(0.0);
        let flush_left = tx0 - bx0 < 4.0;
        let flush_right = bx1 - tx1 < 4.0;

        if flush_left {
            // Left wall goes straight up to the active tab's top-left corner
            push_quarter_arc(&mut pts, egui::pos2(bx0 + tab_r, ty0 + tab_r), tab_r, pi, 1.5 * pi);
        } else {
            // Body top-left corner, then step right and up onto active tab
            push_quarter_arc(&mut pts, egui::pos2(bx0 + r, by0 + r), r, pi, 1.5 * pi);
            pts.push(egui::pos2(tx0, by0));
            push_quarter_arc(&mut pts, egui::pos2(tx0 + tab_r, ty0 + tab_r), tab_r, pi, 1.5 * pi);
        }

        if flush_right {
            // Active tab top-right corner drops straight down body right wall
            push_quarter_arc(
                &mut pts,
                egui::pos2(bx1 - tab_r, ty0 + tab_r),
                tab_r,
                1.5 * pi,
                2.0 * pi,
            );
        } else {
            // Active tab top-right corner, step down to body top edge, then body top-right corner
            push_quarter_arc(
                &mut pts,
                egui::pos2(tx1 - tab_r, ty0 + tab_r),
                tab_r,
                1.5 * pi,
                2.0 * pi,
            );
            pts.push(egui::pos2(tx1, by0));
            push_quarter_arc(
                &mut pts,
                egui::pos2(bx1 - r, by0 + r),
                r,
                1.5 * pi,
                2.0 * pi,
            );
        }
    } else {
        push_quarter_arc(&mut pts, egui::pos2(bx0 + r, by0 + r), r, pi, 1.5 * pi);
        push_quarter_arc(&mut pts, egui::pos2(bx1 - r, by0 + r), r, 1.5 * pi, 2.0 * pi);
    }

    // Bottom-right and bottom-left corners of body
    push_quarter_arc(&mut pts, egui::pos2(bx1 - r, by1 - r), r, 0.0, frac_pi_2);
    push_quarter_arc(&mut pts, egui::pos2(bx0 + r, by1 - r), r, frac_pi_2, pi);
    pts
}

type AltViewDragStart = Option<(usize, [f32; 2], Vec<(PathBuf, String, bool, [f32; 2])>)>;

/// Renders virtualized `List`, `LargeIcons`, or `Cards` view mode inside a pane.
#[allow(clippy::too_many_arguments)]
fn render_alt_view_mode(
    ui: &mut egui::Ui,
    side: PaneSide,
    tab: &mut crate::state::pane::TabState,
    is_active: bool,
    opp_in_archive: bool,
    modal_open: bool,
    in_archive: bool,
    pal: &crate::ui::theme::ThemePalette,
    font_size: f32,
    scroll_to: Option<usize>,
    click_cmd: bool,
    click_shift: bool,
    pointer_pos: Option<egui::Pos2>,
    primary_pressed: bool,
    drag_drop: Option<&DragDropState>,
    thumbnails: Option<&std::collections::HashMap<PathBuf, (egui::TextureHandle, egui::Vec2)>>,
    hovered_folder_drop: &mut Option<(egui::Rect, PathBuf, String)>,
    actions: &mut Vec<PaneViewAction>,
) -> AltViewDragStart {
    let row_count = tab.visible_len();
    let avail_w = ui.available_width().max(120.0);
    let view_mode = tab.view_mode;

    let (cols, item_row_h, gap_x, gap_y): (usize, f32, f32, f32) = match view_mode {
        ViewMode::List => (1, clamp_row_height((font_size + 10.0).max(24.0)), 0.0, 2.0),
        ViewMode::LargeIcons => {
            let tile_w = 112.0;
            let cols = ((avail_w + 8.0) / (tile_w + 8.0)).floor().max(1.0) as usize;
            (cols, 114.0, 8.0, 8.0)
        }
        ViewMode::Cards => {
            let card_w = 196.0;
            let cols = ((avail_w + 8.0) / (card_w + 8.0)).floor().max(1.0) as usize;
            (cols, 58.0, 8.0, 8.0)
        }
        ViewMode::Details => return None,
    };

    let grid_rows = if row_count == 0 {
        0
    } else {
        row_count.div_ceil(cols)
    };
    let stride_h = item_row_h + gap_y;

    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(("alt_view_scroll", side, tab.id, view_mode as u8))
        .auto_shrink([false, false])
        .max_height(ui.available_height().max(1.0));
    if let Some(target_idx) = scroll_to {
        let target_row = target_idx / cols;
        scroll = scroll.vertical_scroll_offset((target_row as f32 * stride_h - stride_h).max(0.0));
    }

    let mut pending_drag_row: Option<(usize, [f32; 2])> = None;
    let mut visible_row_centers: Vec<(PathBuf, String, bool, [f32; 2])> = Vec::new();

    scroll.show_rows(ui, stride_h, grid_rows, |ui, row_range| {
        let cell_w = ((avail_w - gap_x * (cols.saturating_sub(1) as f32)) / cols as f32).max(60.0);
        for grid_row in row_range {
            let start_idx = grid_row * cols;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(gap_x, 0.0);
                for col in 0..cols {
                    let row_idx = start_idx + col;
                    let Some(entry) = tab.visible_entry(row_idx).cloned() else {
                        break;
                    };
                    let (item_rect, resp) = ui.allocate_exact_size(
                        egui::vec2(cell_w, item_row_h),
                        Sense::click_and_drag(),
                    );
                    let is_parent = entry.name == "..";
                    let entry_name_for_drag = format_entry_name(&entry);
                    let item_center = [item_rect.center().x, item_rect.center().y];
                    if !is_parent {
                        visible_row_centers.push((
                            entry.path.clone(),
                            entry_name_for_drag.clone(),
                            entry.is_dir,
                            item_center,
                        ));
                    }
                    if !modal_open
                        && !in_archive
                        && !is_parent
                        && drag_drop.is_none()
                        && !click_cmd
                        && !click_shift
                        && primary_pressed
                        && resp.hovered()
                    {
                        let p = pointer_pos.map_or(item_center, |pos| [pos.x, pos.y]);
                        pending_drag_row = Some((row_idx, p));
                    }
                    if let Some(drag) = drag_drop
                        && drag.active
                        && entry.is_dir
                        && !is_parent
                        && !in_archive
                        && pointer_pos.is_some_and(|p| item_rect.contains(p))
                        && is_valid_drop_target(&drag.items, &entry.path)
                    {
                        *hovered_folder_drop =
                            Some((item_rect, entry.path.clone(), entry_name_for_drag));
                    }
                    let is_cursor = row_idx == tab.cursor_index;
                    let is_selected = tab.selected_paths.contains(&entry.path);
                    let visual_state = classify_row_state(is_cursor, is_selected);
                    let bg = match (is_active, visual_state) {
                        (true, RowVisualState::CursorAndSelected) => pal.cursor_and_selected_bg,
                        (true, RowVisualState::CursorOnly) => pal.cursor_bg,
                        (true, RowVisualState::SelectedOnly) => pal.selected_bg,
                        (false, RowVisualState::CursorOnly | RowVisualState::SelectedOnly | RowVisualState::CursorAndSelected) => pal.inactive_selection_fill,
                        (_, RowVisualState::Normal) => {
                            if resp.hovered() {
                                pal.ghost_btn_hover_bg
                            } else if view_mode == ViewMode::Cards {
                                if ui.visuals().dark_mode {
                                    egui::Color32::from_white_alpha(8)
                                } else {
                                    egui::Color32::from_black_alpha(5)
                                }
                            } else {
                                egui::Color32::TRANSPARENT
                            }
                        }
                    };
                    let fg = if entry.metadata_error.is_some() {
                        pal.error_color
                    } else if matches!(
                        visual_state,
                        RowVisualState::SelectedOnly | RowVisualState::CursorAndSelected
                    ) {
                        pal.selected_text
                    } else if entry.is_dir {
                        pal.dir_color
                    } else if is_supported_archive(&entry.path) {
                        pal.archive_color
                    } else {
                        pal.file_color
                    };

                    if ui.is_rect_visible(item_rect) {
                        let painter = ui.painter();
                        let corner = match view_mode {
                            ViewMode::List => 5,
                            ViewMode::LargeIcons => 7,
                            ViewMode::Cards => 8,
                            ViewMode::Details => 0,
                        };
                        if bg != egui::Color32::TRANSPARENT {
                            painter.rect_filled(item_rect, egui::CornerRadius::same(corner), bg);
                        }
                        if is_active && is_cursor {
                            painter.rect_stroke(
                                item_rect,
                                egui::CornerRadius::same(corner),
                                Stroke::new(1.0, pal.accent_cursor_stroke.gamma_multiply(0.7)),
                                egui::StrokeKind::Inside,
                            );
                        } else if view_mode == ViewMode::Cards && visual_state == RowVisualState::Normal {
                            painter.rect_stroke(
                                item_rect,
                                egui::CornerRadius::same(corner),
                                Stroke::new(0.5, pal.toolbar_divider),
                                egui::StrokeKind::Inside,
                            );
                        }

                        let icon = entry_icon(&entry);
                        let alt_theme_mode = if ui.visuals().dark_mode {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        };
                        let icon_color = if matches!(
                            visual_state,
                            RowVisualState::SelectedOnly | RowVisualState::CursorAndSelected
                        ) {
                            fg
                        } else {
                            crate::ui::icons::entry_icon_color(&entry, alt_theme_mode, fg)
                        };
                        let name = format_entry_name(&entry);
                        let size_text = format_entry_size(&entry);

                        match view_mode {
                            ViewMode::List => {
                                crate::ui::icons::paint_centered_icon_label_preview(
                                    ui,
                                    item_rect,
                                    icon,
                                    (font_size + 1.5).clamp(13.0, 18.0),
                                    icon_color,
                                    &name,
                                    font_size,
                                    fg,
                                    &size_text,
                                );
                            }
                            ViewMode::LargeIcons => {
                                let content_w = (item_rect.width() - 10.0).max(48.0);
                                let thumb_h = 68.0;
                                let thumb_box = egui::Rect::from_center_size(
                                    egui::pos2(
                                        item_rect.center().x,
                                        item_rect.top() + 6.0 + thumb_h * 0.5,
                                    ),
                                    egui::vec2(content_w, thumb_h),
                                );
                                let is_video = !entry.is_dir
                                    && crate::io::preview::is_video_file(&entry.path);
                                let supports_thumb = !entry.is_dir
                                    && (crate::io::preview::is_supported_image_extension(&entry.path)
                                        || crate::io::preview::is_supported_pdf_extension(
                                            &entry.path,
                                        )
                                        || is_video);
                                let cached_thumb = thumbnails.and_then(|map| map.get(&entry.path));
                                if let Some((tex, px_size)) = cached_thumb {
                                    // Uniform full-width cover crop (`object-fit: cover`) so portrait,
                                    // 4:3, and 16:9 thumbnails all align cleanly to the max filename width.
                                    let img_aspect =
                                        (px_size.x / px_size.y.max(1.0)).clamp(0.1, 10.0);
                                    let box_aspect =
                                        (thumb_box.width() / thumb_box.height().max(1.0)).max(0.1);
                                    let uv = if img_aspect >= box_aspect {
                                        let visible_u = (box_aspect / img_aspect).clamp(0.05, 1.0);
                                        let u0 = (1.0 - visible_u) * 0.5;
                                        egui::Rect::from_min_max(
                                            egui::pos2(u0, 0.0),
                                            egui::pos2(u0 + visible_u, 1.0),
                                        )
                                    } else {
                                        let visible_v = (img_aspect / box_aspect).clamp(0.05, 1.0);
                                        // Slightly bias vertical crop upward to keep faces/subjects framed.
                                        let v0 = (1.0 - visible_v) * 0.35;
                                        egui::Rect::from_min_max(
                                            egui::pos2(0.0, v0),
                                            egui::pos2(1.0, v0 + visible_v),
                                        )
                                    };
                                    let draw_rect = thumb_box;
                                    painter.rect_stroke(
                                        draw_rect.expand(0.5),
                                        egui::CornerRadius::same(4),
                                        Stroke::new(0.5, pal.toolbar_divider),
                                        egui::StrokeKind::Outside,
                                    );
                                    painter.image(
                                        tex.id(),
                                        draw_rect,
                                        uv,
                                        egui::Color32::WHITE,
                                    );
                                    if is_video {
                                        let badge_center = egui::pos2(
                                            draw_rect.right() - 8.5,
                                            draw_rect.bottom() - 8.5,
                                        );
                                        painter.circle_filled(
                                            badge_center,
                                            6.5,
                                            egui::Color32::from_black_alpha(175),
                                        );
                                        painter.text(
                                            badge_center + egui::vec2(0.6, 0.0),
                                            egui::Align2::CENTER_CENTER,
                                            Icon::Play.unicode(),
                                            egui::FontId::new(8.0, crate::ui::icons::lucide_family()),
                                            egui::Color32::WHITE,
                                        );
                                    }
                                } else {
                                    if supports_thumb {
                                        actions.push(PaneViewAction::RequestThumbnail(
                                            entry.path.clone(),
                                        ));
                                    }
                                    let icon_galley = painter.layout_no_wrap(
                                        icon.unicode().to_string(),
                                        egui::FontId::new(40.0, crate::ui::icons::lucide_family()),
                                        icon_color,
                                    );
                                    let icon_pos = egui::pos2(
                                        item_rect.center().x - icon_galley.size().x * 0.5,
                                        thumb_box.center().y - icon_galley.size().y * 0.5,
                                    );
                                    painter.galley(icon_pos, icon_galley, icon_color);
                                }

                                let mut name_job = egui::text::LayoutJob::single_section(
                                    name,
                                    egui::TextFormat {
                                        font_id: egui::FontId::proportional(
                                            (font_size - 0.5).max(11.0),
                                        ),
                                        color: fg,
                                        ..Default::default()
                                    },
                                );
                                name_job.wrap = egui::text::TextWrapping {
                                    max_width: content_w,
                                    max_rows: 2,
                                    break_anywhere: true,
                                    overflow_character: Some('…'),
                                };
                                name_job.halign = Align::Center;
                                let name_galley = painter.layout_job(name_job);
                                painter.galley(
                                    egui::pos2(item_rect.center().x, item_rect.top() + 79.0),
                                    name_galley,
                                    fg,
                                );
                            }
                            ViewMode::Cards => {
                                let icon_box = egui::Rect::from_center_size(
                                    egui::pos2(item_rect.left() + 26.0, item_rect.center().y),
                                    egui::vec2(34.0, 34.0),
                                );
                                painter.rect_filled(
                                    icon_box,
                                    egui::CornerRadius::same(7),
                                    icon_color.gamma_multiply(0.14),
                                );
                                let icon_galley = painter.layout_no_wrap(
                                    icon.unicode().to_string(),
                                    egui::FontId::new(18.0, crate::ui::icons::lucide_family()),
                                    icon_color,
                                );
                                let icon_cy = if icon_galley.mesh_bounds.is_positive() {
                                    icon_galley.mesh_bounds.center().y
                                } else {
                                    icon_galley.size().y * 0.5
                                };
                                painter.galley(
                                    egui::pos2(
                                        icon_box.center().x - icon_galley.size().x * 0.5,
                                        icon_box.center().y - icon_cy,
                                    ),
                                    icon_galley,
                                    icon_color,
                                );

                                let text_left = icon_box.right() + 10.0;
                                let max_tw = (item_rect.right() - text_left - 8.0).max(20.0);
                                let mut name_job = egui::text::LayoutJob::single_section(
                                    name,
                                    egui::TextFormat {
                                        font_id: egui::FontId::proportional(font_size),
                                        color: fg,
                                        ..Default::default()
                                    },
                                );
                                name_job.wrap = egui::text::TextWrapping::truncate_at_width(max_tw);
                                let name_galley = painter.layout_job(name_job);
                                painter.galley(
                                    egui::pos2(text_left, item_rect.top() + 11.0),
                                    name_galley,
                                    fg,
                                );

                                let subtitle = if entry.is_dir {
                                    format!("<DIR> · {}", format_modified(entry.modified))
                                } else {
                                    format!(
                                        "{} · {}",
                                        size_text,
                                        format_modified(entry.modified)
                                    )
                                };
                                let mut sub_job = egui::text::LayoutJob::single_section(
                                    subtitle,
                                    egui::TextFormat {
                                        font_id: egui::FontId::monospace(10.5),
                                        color: pal.text_secondary,
                                        ..Default::default()
                                    },
                                );
                                sub_job.wrap = egui::text::TextWrapping::truncate_at_width(max_tw);
                                let sub_galley = painter.layout_job(sub_job);
                                painter.galley(
                                    egui::pos2(text_left, item_rect.top() + 33.0),
                                    sub_galley,
                                    pal.text_secondary,
                                );
                            }
                            ViewMode::Details => {}
                        }
                    }

                    if !modal_open && resp.clicked() {
                        actions.push(PaneViewAction::FocusPane(side));
                        actions.push(PaneViewAction::SelectRow {
                            side,
                            row: row_idx,
                            cmd_or_ctrl: click_cmd,
                            shift: click_shift,
                        });
                    }
                    if !modal_open && resp.double_clicked() {
                        actions.push(PaneViewAction::FocusPane(side));
                        actions.push(PaneViewAction::OpenRow(side, row_idx));
                    }
                    if !modal_open {
                        resp.context_menu(|ui| {
                            if !tab.selected_paths.contains(&entry.path) {
                                tab.cursor_index = row_idx;
                            }
                            context_menu_action(
                                ui,
                                tab,
                                opp_in_archive,
                                AppAction::OpenExternal,
                                crate::ui::i18n::t(ui.ctx(), "打开", "Open"),
                                side,
                                actions,
                            );
                            context_menu_action(
                                ui,
                                tab,
                                opp_in_archive,
                                AppAction::CopyOrExtract,
                                crate::ui::i18n::t(ui.ctx(), "复制到对侧面板 (F5)", "Copy to Opposite Pane (F5)"),
                                side,
                                actions,
                            );
                            context_menu_action(
                                ui,
                                tab,
                                opp_in_archive,
                                AppAction::TrashDelete,
                                crate::ui::i18n::t(ui.ctx(), "移入回收站 (F8)", "Move to Trash (F8)"),
                                side,
                                actions,
                            );
                            context_menu_action(
                                ui,
                                tab,
                                opp_in_archive,
                                AppAction::OpenProperties,
                                crate::ui::i18n::t(ui.ctx(), "属性 (Alt+Enter)", "Properties (Alt+Enter)"),
                                side,
                                actions,
                            );
                        });
                    }
                }
            });
            if gap_y > 0.0 {
                ui.add_space(gap_y);
            }
        }
    });

    pending_drag_row.map(|(row, pos)| (row, pos, visible_row_centers))
}

fn context_menu_action(
    ui: &mut egui::Ui,
    tab: &crate::state::pane::TabState,
    opp_in_archive: bool,
    action: AppAction,
    label: &str,
    side: PaneSide,
    actions: &mut Vec<PaneViewAction>,
) {
    let enabled = can_execute_for_tab(tab, opp_in_archive, false, false, false, action);
    let theme_mode = if ui.visuals().dark_mode {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    let btn = if let Some(ic) = menu_icon_for_action(
        action,
        tab.show_hidden,
        tab.archive_location.is_some(),
        theme_mode,
    ) {
        egui::Button::new(icon_label_job(ic, 16.0, label, 13.5))
    } else {
        egui::Button::new(label)
    };
    if ui.add_enabled(enabled, btn).clicked() {
        actions.push(PaneViewAction::FocusPane(side));
        actions.push(PaneViewAction::ContextAppAction(side, action));
        ui.close();
    }
}

fn centered_cell(
    ui: &mut egui::Ui,
    layout: egui::Layout,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let mut rect = ui.max_rect();
    rect.min.y = (rect.min.y + 3.0).min(rect.max.y);
    let cell_h = rect.height().max(1.0);
    let prev_interact_y = ui.spacing().interact_size.y;
    ui.spacing_mut().interact_size.y = cell_h;
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect).layout(layout),
        add_contents,
    );
    ui.spacing_mut().interact_size.y = prev_interact_y;
}

fn sort_header_button(
    ui: &mut egui::Ui,
    title: &str,
    column: SortColumn,
    sort_order: crate::state::pane::SortOrder,
) -> bool {
    let is_sorted = sort_order.column == column;
    let label = if is_sorted {
        let arrow = if sort_order.ascending { "▲" } else { "▼" };
        format!("{title} {arrow}")
    } else {
        title.to_string()
    };
    let color = if is_sorted {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let mut rt = RichText::new(label).size(12.0).color(color);
    if is_sorted {
        rt = rt.strong();
    }
    ui.add(egui::Button::new(rt).frame(false)).clicked()
}

fn format_entry_name(entry: &DirEntryInfo) -> String {
    if entry.is_symlink {
        format!("{} ->", entry.name)
    } else {
        entry.name.clone()
    }
}

fn format_entry_size(entry: &DirEntryInfo) -> String {
    if entry.is_dir {
        return match entry.size {
            Some(bytes) => format_bytes(bytes),
            None => "<DIR>".to_string(),
        };
    }
    match entry.size {
        Some(bytes) => format_bytes(bytes),
        None => "?".to_string(),
    }
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else if b < TB {
        format!("{:.2} GB", b / GB)
    } else {
        format!("{:.2} TB", b / TB)
    }
}

/// Formats the three-line tooltip summary for a `DiskSpaceInfo` snapshot.
#[allow(dead_code)]
pub(crate) fn format_disk_space_rows(space: DiskSpaceInfo) -> [(&'static str, String); 3] {
    format_disk_space_rows_localized(space, crate::state::persist::Language::ZhCn)
}

pub(crate) fn format_disk_space_rows_localized(
    space: DiskSpaceInfo,
    lang: crate::state::persist::Language,
) -> [(&'static str, String); 3] {
    let pct = space.usage_ratio() * 100.0;
    [
        (
            crate::ui::i18n::tr(lang, "总容量", "Total"),
            format_bytes(space.total_bytes),
        ),
        (
            crate::ui::i18n::tr(lang, "已用容量", "Used"),
            format!("{} ({pct:.1}%)", format_bytes(space.used_bytes)),
        ),
        (
            crate::ui::i18n::tr(lang, "剩余容量", "Free"),
            format_bytes(space.available_bytes),
        ),
    ]
}

struct DiskUsageBarStyle<'a> {
    id_salt: (PaneSide, u64),
    is_loading: bool,
    is_active: bool,
    theme_mode: ThemeMode,
    pal: &'a ThemePalette,
}

/// Renders a sleek horizontal disk occupancy progress bar (no inline numbers) below the path bar,
/// revealing total, used, and remaining disk capacity on mouse hover.
fn render_disk_usage_bar(
    ui: &mut egui::Ui,
    disk_space: Option<DiskSpaceInfo>,
    style: &DiskUsageBarStyle<'_>,
) {
    if disk_space.is_none() && !style.is_loading {
        return;
    }

    let width = ui.available_width().max(36.0);
    let (hit_rect, resp) = ui.allocate_exact_size(egui::vec2(width, 14.0), Sense::hover());
    let hovered = resp.hovered() && disk_space.is_some();

    if ui.is_rect_visible(hit_rect) {
        let icon_color = if hovered {
            style.pal.text_primary
        } else if disk_space.is_some_and(|s| s.usage_ratio() >= 0.90) {
            style.pal.error_color
        } else {
            style.pal.text_secondary
        };
        let icon_galley = ui.painter().layout_no_wrap(
            Icon::HardDrive.unicode().to_string(),
            egui::FontId::new(11.5, crate::ui::icons::lucide_family()),
            icon_color,
        );
        let icon_cy = if icon_galley.mesh_bounds.is_positive() {
            icon_galley.mesh_bounds.center().y
        } else {
            icon_galley.size().y * 0.5
        };
        let icon_w = icon_galley.size().x;
        ui.painter().galley(
            egui::pos2(hit_rect.left(), hit_rect.center().y - icon_cy),
            icon_galley,
            icon_color,
        );

        let gap = 5.0;
        let track_left = hit_rect.left() + icon_w + gap;
        let track_w = (hit_rect.right() - track_left).max(0.0);
        let bar_h = if hovered { 4.5 } else { 3.5 };
        let track_rect = egui::Rect::from_min_size(
            egui::pos2(track_left, hit_rect.center().y - bar_h * 0.5),
            egui::vec2(track_w, bar_h),
        );
        let radius = egui::CornerRadius::same(2);
        let track_fill = match style.theme_mode {
            ThemeMode::Dark => egui::Color32::from_white_alpha(if hovered { 32 } else { 18 }),
            ThemeMode::Light => egui::Color32::from_black_alpha(if hovered { 26 } else { 15 }),
        };
        ui.painter().rect_filled(track_rect, radius, track_fill);

        if let Some(space) = disk_space {
            let ratio = space.usage_ratio();
            if ratio > 0.0 && track_rect.width() > 0.0 {
                let fill_color = if ratio >= 0.90 {
                    style.pal.error_color
                } else if ratio >= 0.80 {
                    style.pal.folder_accent
                } else if hovered || style.is_active {
                    style.pal.active_border
                } else {
                    style.pal.accent_primary.gamma_multiply(0.72)
                };
                let fill_w = (track_rect.width() * ratio)
                    .max(bar_h.min(track_rect.width()))
                    .min(track_rect.width());
                let fill_rect =
                    egui::Rect::from_min_size(track_rect.min, egui::vec2(fill_w, bar_h));
                ui.painter().rect_filled(fill_rect, radius, fill_color);
            }
        }
    }

    if hovered && let Some(space) = disk_space {
        let pal = style.pal;
        let id_salt = style.id_salt;
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            resp.layer_id,
            resp.id,
            egui::PopupAnchor::Pointer,
        )
        .gap(10.0)
        .show(|ui| {
            let lang = crate::ui::i18n::current_language(ui.ctx());
            let rows = format_disk_space_rows_localized(space, lang);
            egui::Grid::new(("disk_usage_tooltip", id_salt.0, id_salt.1))
                .num_columns(2)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    for (label, value) in rows {
                        ui.label(RichText::new(label).color(pal.text_secondary));
                        ui.label(RichText::new(value).strong().color(pal.text_primary));
                        ui.end_row();
                    }
                });
        });
    }
}

pub(crate) fn format_modified(time: Option<SystemTime>) -> String {
    let Some(t) = time else {
        return "-".to_string();
    };
    let Ok(dur) = t.duration_since(UNIX_EPOCH) else {
        return "-".to_string();
    };
    let secs = dur.as_secs() as i64;
    // Format as UTC YYYY-MM-DD HH:MM without pulling an extra datetime crate.
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

/// Renders the floating drag preview card(s) with a smooth multi-item gathering animation.
pub fn render_drag_overlay(
    ctx: &egui::Context,
    drag: &DragDropState,
    theme_mode: ThemeMode,
    accent_color: AccentColor,
) {
    if !drag.active || drag.items.is_empty() {
        return;
    }
    let Some(pointer_pos) = ctx.input(|i| i.pointer.interact_pos()) else {
        return;
    };

    const GATHER_DURATION_SECS: f32 = 0.24;
    let elapsed = drag
        .started_at
        .map_or(GATHER_DURATION_SECS, |t| t.elapsed().as_secs_f32());
    let t = (elapsed / GATHER_DURATION_SECS).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t).powi(3);
    if t < 1.0 {
        ctx.request_repaint();
    }

    let pal = palette_with_accent(theme_mode, accent_color);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("luna_drag_drop_overlay"),
    ));

    let anchor = pointer_pos + egui::vec2(104.0, 26.0);
    let max_cards = drag.items.len().min(6);
    let base_size = egui::vec2(188.0, 30.0);

    for idx in (0..max_cards).rev() {
        let item = &drag.items[idx];
        let origin = egui::pos2(item.origin_pos[0], item.origin_pos[1]);
        let mut delta = origin - anchor;
        let len = delta.length();
        if len > 170.0 {
            delta = (delta / len) * 170.0;
        } else if max_cards > 1 && len < 14.0 {
            let angle = (idx as f32) * 1.15;
            let dist = 26.0 + (idx as f32) * 12.0;
            delta = egui::vec2(angle.cos() * dist, angle.sin() * dist);
        }
        let start_center = anchor + delta;
        let stack_offset = egui::vec2(idx as f32 * 3.0, idx as f32 * 3.0);
        let end_center = anchor + stack_offset;
        let center = start_center.lerp(end_center, ease);

        let scale = if idx == 0 { 1.0 } else { 0.93 + 0.07 * ease };
        let card_rect = egui::Rect::from_center_size(center, base_size * scale);
        let alpha = if idx == 0 {
            0.97
        } else {
            (0.70 - idx as f32 * 0.08).max(0.28)
        };

        let shadow_rect = card_rect.translate(egui::vec2(0.0, 3.0));
        painter.rect_filled(
            shadow_rect,
            egui::CornerRadius::same(7),
            egui::Color32::from_black_alpha((42.0 * alpha) as u8),
        );
        painter.rect_filled(
            card_rect,
            egui::CornerRadius::same(7),
            pal.pane_bg.gamma_multiply(alpha),
        );
        let stroke_color = if idx == 0 {
            pal.accent_border
        } else {
            pal.inactive_border.gamma_multiply(alpha)
        };
        painter.rect_stroke(
            card_rect,
            egui::CornerRadius::same(7),
            Stroke::new(if idx == 0 { 1.25 } else { 1.0 }, stroke_color),
            egui::StrokeKind::Inside,
        );

        if idx == 0 || t < 0.90 {
            let icon = if item.is_dir {
                Icon::Folder
            } else {
                Icon::File
            };
            let icon_color = if item.is_dir {
                pal.dir_color
            } else {
                pal.text_primary
            }
            .gamma_multiply(alpha);
            let icon_galley = painter.layout_no_wrap(
                icon.unicode().to_string(),
                egui::FontId::new(14.0, crate::ui::icons::lucide_family()),
                icon_color,
            );
            let icon_pos = egui::pos2(
                card_rect.left() + 10.0,
                card_rect.center().y - icon_galley.size().y * 0.5,
            );
            painter.galley(icon_pos, icon_galley, icon_color);

            let mut name_text = item.name.clone();
            if name_text.chars().count() > 18 {
                let clipped: String = name_text.chars().take(17).collect();
                name_text = format!("{clipped}…");
            }
            let text_color = pal.text_primary.gamma_multiply(alpha);
            let text_galley = painter.layout_no_wrap(
                name_text,
                egui::FontId::proportional(12.5),
                text_color,
            );
            let text_pos = egui::pos2(
                card_rect.left() + 30.0,
                card_rect.center().y - text_galley.size().y * 0.5,
            );
            painter.galley(text_pos, text_galley, text_color);
        }

        if idx == 0 && drag.items.len() > 1 {
            let count_galley = painter.layout_no_wrap(
                drag.items.len().to_string(),
                egui::FontId::proportional(11.0),
                pal.accent_on_primary,
            );
            let badge_w = (count_galley.size().x + 10.0).max(20.0);
            let badge_h = 18.0;
            let badge_rect = egui::Rect::from_center_size(
                egui::pos2(card_rect.right() - 4.0, card_rect.top() + 2.0),
                egui::vec2(badge_w, badge_h),
            );
            painter.rect_filled(badge_rect, egui::CornerRadius::same(9), pal.accent_primary);
            painter.galley(
                badge_rect.center() - count_galley.size() * 0.5,
                count_galley,
                pal.accent_on_primary,
            );
        }
    }

    if drag.hovered_favorites || drag.hovered_quick_apps {
        let label = if drag.hovered_quick_apps {
            crate::ui::i18n::t(ctx, "添加到应用直达", "Add to Quick Launch")
        } else {
            crate::ui::i18n::t(ctx, "添加到个人收藏", "Add to Favorites")
        };
        let hint_galley = painter.layout_no_wrap(
            label.to_string(),
            egui::FontId::proportional(11.5),
            pal.accent_on_primary,
        );
        let pill_rect = egui::Rect::from_center_size(
            anchor + egui::vec2(0.0, 29.0),
            hint_galley.size() + egui::vec2(16.0, 8.0),
        );
        painter.rect_filled(pill_rect, egui::CornerRadius::same(10), pal.accent_primary);
        painter.galley(
            pill_rect.center() - hint_galley.size() * 0.5,
            hint_galley,
            pal.accent_on_primary,
        );
    } else if let Some(target) = &drag.hovered_target {
        let hint = match &target.folder_name {
            Some(name) => match crate::ui::i18n::current_language(ctx) {
                crate::state::persist::Language::ZhCn => format!("拖放到: {name}"),
                crate::state::persist::Language::EnUs => format!("Drop into: {name}"),
            },
            None => crate::ui::i18n::t(ctx, "拖放到此目录", "Drop into this folder").to_string(),
        };
        let hint_galley = painter.layout_no_wrap(
            hint,
            egui::FontId::proportional(11.5),
            pal.accent_on_primary,
        );
        let pill_rect = egui::Rect::from_center_size(
            anchor + egui::vec2(0.0, 29.0),
            hint_galley.size() + egui::vec2(16.0, 8.0),
        );
        painter.rect_filled(pill_rect, egui::CornerRadius::same(10), pal.accent_primary);
        painter.galley(
            pill_rect.center() - hint_galley.size() * 0.5,
            hint_galley,
            pal.accent_on_primary,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::build_font_definitions;

    #[test]
    fn format_bytes_and_disk_space_tooltip_rows_format_gb_tb_and_percentage() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(10 * 1024 * 1024 * 1024), "10.00 GB");
        assert_eq!(format_bytes(2 * 1024_u64.pow(4)), "2.00 TB");

        let space = DiskSpaceInfo {
            total_bytes: 1000 * 1024_u64.pow(3),
            used_bytes: 625 * 1024_u64.pow(3),
            available_bytes: 375 * 1024_u64.pow(3),
        };
        let rows = format_disk_space_rows(space);
        assert_eq!(rows[0], ("总容量", "1000.00 GB".to_string()));
        assert_eq!(rows[1], ("已用容量", "625.00 GB (62.5%)".to_string()));
        assert_eq!(rows[2], ("剩余容量", "375.00 GB".to_string()));
    }

    fn shape_contains_text(shape: &egui::epaint::Shape) -> bool {
        match shape {
            egui::epaint::Shape::Text(_) => true,
            egui::epaint::Shape::Vec(items) => items.iter().any(shape_contains_text),
            _ => false,
        }
    }

    #[test]
    fn disk_usage_bar_renders_without_inline_text_and_keeps_stable_height_on_hover() {
        let ctx = egui::Context::default();
        ctx.set_fonts(build_font_definitions(&[]));
        let pal = palette_with_accent(ThemeMode::Dark, AccentColor::LunaPurple);
        let style = DiskUsageBarStyle {
            id_salt: (PaneSide::Left, 1),
            is_loading: false,
            is_active: true,
            theme_mode: ThemeMode::Dark,
            pal: &pal,
        };
        let space = DiskSpaceInfo {
            total_bytes: 500 * 1024_u64.pow(3),
            used_bytes: 250 * 1024_u64.pow(3),
            available_bytes: 250 * 1024_u64.pow(3),
        };

        let mut bar_center = egui::Pos2::ZERO;
        let mut after_y_idle = 0.0_f32;
        let mut idle_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 200.0),
                )),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let top = ui.cursor().min;
                    render_disk_usage_bar(ui, Some(space), &style);
                    after_y_idle = ui.cursor().min.y;
                    bar_center = egui::pos2(top.x + 100.0, top.y + 5.0);
                });
            },
        );
        idle_out.textures_delta.clear();
        let idle_has_label_text = idle_out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                egui::Shape::Text(t) if t.galley.job.text.chars().any(|c| c.is_alphanumeric())
            )
        });
        assert!(
            !idle_has_label_text,
            "disk usage bar must not display numbers/text inline by default (icon glyph only)"
        );

        let mut after_y_hover = 0.0_f32;
        let mut hover_has_text = false;
        for frame in 0..2 {
            let mut hover_out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 200.0),
                    )),
                    // Immediately after moving the pointer (well under default 0.5s tooltip_delay).
                    time: Some(0.01 + frame as f64 * 0.016),
                    events: vec![egui::Event::PointerMoved(bar_center)],
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        render_disk_usage_bar(ui, Some(space), &style);
                        after_y_hover = ui.cursor().min.y;
                    });
                },
            );
            hover_out.textures_delta.clear();
            if hover_out
                .shapes
                .iter()
                .any(|cs| shape_contains_text(&cs.shape))
            {
                hover_has_text = true;
            }
        }
        assert!(
            (after_y_hover - after_y_idle).abs() < 0.01,
            "disk usage bar height must not jitter on hover: idle={after_y_idle}, hover={after_y_hover}"
        );
        assert!(
            hover_has_text,
            "hovering disk usage bar must immediately render tooltip capacity details"
        );
    }

    #[test]
    fn pane_frame_never_overflows_into_bottom_status_bar() {
        let ctx = egui::Context::default();
        ctx.set_fonts(build_font_definitions(&[]));

        let mut pane = PaneState::new(1, PathBuf::from("/tmp"));
        pane.active_tab_mut().disk_space = Some(DiskSpaceInfo {
            total_bytes: 500 * 1024_u64.pow(3),
            used_bytes: 250 * 1024_u64.pow(3),
            available_bytes: 250 * 1024_u64.pow(3),
        });
        pane.active_tab_mut().is_loading = false;
        let mut inline_rename = None;
        let col_widths = ColumnWidths::default();
        let cfg = PaneRenderConfig {
            is_active: true,
            opp_in_archive: false,
            modal_open: false,
            column_widths: &col_widths,
            column_reset_epoch: 0,
            theme_mode: ThemeMode::Dark,
            accent_color: AccentColor::LunaPurple,
            file_list_font_size: 13.0,
            drag_drop: None,
            thumbnails: None,
        };

        for screen_size in [egui::vec2(1280.0, 800.0), egui::vec2(1024.0, 520.0)] {
            let mut pane_bottom = 0.0_f32;
            for frame_idx in 0..2 {
                let mut status_bar_rect = egui::Rect::NOTHING;
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            screen_size,
                        )),
                        time: Some(frame_idx as f64 * 0.016),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let status_resp = egui::Panel::bottom("luna_central_status_bar")
                                .show_separator_line(false)
                                .frame(egui::Frame::new().inner_margin(egui::Margin {
                                    left: 0,
                                    right: 0,
                                    top: 6,
                                    bottom: 0,
                                }))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().interact_size.y = 20.0;
                                        ui.label("已添加 1 个应用到应用直达");
                                        let _ = ui.small_button("Dismiss");
                                    });
                                });
                            status_bar_rect = status_resp.response.rect;

                            let avail = ui.available_height();
                            let resp = ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), avail),
                                egui::Layout::top_down(Align::Min),
                                |ui| {
                                    let _ = render_pane(
                                        ui,
                                        PaneSide::Left,
                                        &mut pane,
                                        &mut inline_rename,
                                        &cfg,
                                    );
                                },
                            );
                            pane_bottom = resp.response.rect.max.y;
                        });
                    },
                );
                out.textures_delta.clear();

                if frame_idx >= 1 {
                    assert!(status_bar_rect.is_positive(), "status bar rect");
                    assert!(
                        pane_bottom <= status_bar_rect.min.y + 0.5,
                        "screen {screen_size:?}: pane bottom ({pane_bottom}) overflowed into status bar top ({})",
                        status_bar_rect.min.y
                    );
                }
            }
        }
    }

    #[test]
    fn active_light_pane_always_paints_zebra_stripes() {
        let ctx = egui::Context::default();
        ctx.set_fonts(build_font_definitions(&[]));
        // Simulate Windows reporting dark OS theme while the app uses Light mode.
        ctx.set_theme(egui::Theme::Dark);
        crate::ui::theme::apply_theme(&ctx, ThemeMode::Light, AccentColor::SystemBlue);

        let pal = palette_with_accent(ThemeMode::Light, AccentColor::SystemBlue);
        let mut pane = crate::state::pane::PaneState::new(1, PathBuf::from("/tmp"));
        pane.active_tab_mut().entries = (0..6)
            .map(|i| DirEntryInfo {
                name: format!("file_{i}.txt"),
                path: PathBuf::from(format!("/tmp/file_{i}.txt")),
                is_dir: false,
                is_symlink: false,
                is_hidden: false,
                size: Some(123),
                modified: None,
                metadata_error: None,
            })
            .collect();
        pane.active_tab_mut().is_loading = false;
        let mut inline_rename = None;
        let widths = crate::state::persist::ColumnWidths::default();
        let cfg = PaneRenderConfig {
            is_active: true,
            opp_in_archive: false,
            modal_open: false,
            column_widths: &widths,
            column_reset_epoch: 0,
            theme_mode: ThemeMode::Light,
            accent_color: AccentColor::SystemBlue,
            file_list_font_size: 13.0,
            drag_drop: None,
            thumbnails: None,
        };

        let mut saw_stripe = false;
        for frame_idx in 0..2 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 500.0),
                    )),
                    time: Some(frame_idx as f64 * 0.016),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let _ = render_pane(ui, PaneSide::Left, &mut pane, &mut inline_rename, &cfg);
                    });
                },
            );
            out.textures_delta.clear();
            if frame_idx == 1 {
                saw_stripe = out.shapes.iter().any(|cs| {
                    matches!(&cs.shape, egui::Shape::Rect(r) if r.fill == pal.zebra_bg)
                });
            }
        }
        assert!(
            saw_stripe,
            "expected TableBuilder to emit zebra stripe rects filled with {:?} in light mode",
            pal.zebra_bg
        );
    }
}

use crate::io::archive::is_supported_archive;
use crate::io::dir::entry_extension;
use crate::io::DirEntryInfo;
use crate::state::actions::{can_execute_for_tab, AppAction};
use crate::state::pane::{split_breadcrumb_segments, PaneState, SortColumn, TabLockMode};
use crate::state::persist::{AccentColor, ColumnWidths, ThemeMode};
use crate::state::PaneSide;
use crate::ui::icons::{
    entry_icon, ghost_icon_button, icon_colored, icon_label_job, icon_rich_text,
    menu_icon_for_action, COMPACT_ICON_BUTTON_SIZE,
};
use crate::ui::theme::{
    clamp_row_height, classify_row_state, palette_with_accent, RowVisualState,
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
    Refresh(PaneSide),
    ToggleHidden(PaneSide),
    ChangeSort(PaneSide, SortColumn),
    NewTab(PaneSide),
    CloseTab(PaneSide, usize),
    SwitchTab(PaneSide, usize),
    SetTabLock(PaneSide, usize, TabLockMode),
    ReturnToLockedDir(PaneSide, usize),
    ContextAppAction(PaneSide, AppAction),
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
}

/// Renders one pane (path bar, virtualized file table, and status footer).
pub fn render_pane(
    ui: &mut egui::Ui,
    side: PaneSide,
    pane: &mut PaneState,
    cfg: &PaneRenderConfig<'_>,
) -> Vec<PaneViewAction> {
    let mut actions = Vec::new();
    let is_active = cfg.is_active;
    let opp_in_archive = cfg.opp_in_archive;
    let modal_open = cfg.modal_open;
    let column_widths = cfg.column_widths;
    let pal = palette_with_accent(cfg.theme_mode, cfg.accent_color);

    let border_color = if is_active {
        pal.active_border.gamma_multiply(0.85)
    } else {
        pal.inactive_border
    };
    let border_width = if is_active { 1.5 } else { 1.0 };
    let pane_fill = if is_active {
        pal.pane_bg
    } else {
        pal.inactive_pane_bg
    };

    let frame_resp = egui::Frame::group(ui.style())
        .fill(pane_fill)
        .stroke(Stroke::new(border_width, border_color))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());

            // Per-pane independent horizontal scrollable tab bar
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

            crate::ui::centered_row(ui, 26.0, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt(("pane_tabs", side))
                    .max_width((ui.available_width() - 32.0).max(60.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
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
                                    TabLockMode::Locked => format!("{full_path}\n[已锁定标签]"),
                                    TabLockMode::LockedAllowChange => {
                                        format!("{full_path}\n[已锁定（允许目录变更）]")
                                    }
                                };
                                let (fill, stroke, text_color) = if selected {
                                    (
                                        pal.ghost_btn_toggled_bg,
                                        Stroke::new(1.0, pal.ghost_btn_toggled_stroke),
                                        pal.active_border,
                                    )
                                } else {
                                    (
                                        pal.ghost_btn_inactive_bg,
                                        Stroke::NONE,
                                        pal.text_secondary,
                                    )
                                };
                                let tab_frame = egui::Frame::new()
                                    .fill(fill)
                                    .stroke(stroke)
                                    .corner_radius(6.0)
                                    .inner_margin(egui::Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            match lock_mode {
                                                TabLockMode::Locked => {
                                                    ui.add(
                                                        egui::Label::new(
                                                            icon_rich_text(Icon::Lock, 12.5)
                                                                .color(text_color),
                                                        )
                                                        .selectable(false),
                                                    );
                                                }
                                                TabLockMode::LockedAllowChange => {
                                                    ui.add(
                                                        egui::Label::new(
                                                            icon_rich_text(Icon::LockOpen, 12.5)
                                                                .color(text_color),
                                                        )
                                                        .selectable(false),
                                                    );
                                                }
                                                TabLockMode::Unlocked => {}
                                            }
                                            let mut title_rt = RichText::new(label).color(text_color);
                                            if selected {
                                                title_rt = title_rt.strong();
                                            }
                                            let tab_resp = ui
                                                .add(
                                                    egui::Button::new(title_rt)
                                                        .frame(false)
                                                        .min_size(egui::vec2(0.0, 20.0)),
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
                                                    .checkbox(&mut locked_checked.clone(), "锁定标签")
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
                                                        "锁定标签（允许目录变更）",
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
                                                    && ui.button("回到锁定目录").clicked()
                                                {
                                                    actions.push(PaneViewAction::ReturnToLockedDir(
                                                        side, idx,
                                                    ));
                                                    ui.close();
                                                }
                                                ui.separator();
                                                if ui.button("新建标签页 (Cmd/Ctrl+T)").clicked() {
                                                    actions.push(PaneViewAction::FocusPane(side));
                                                    actions.push(PaneViewAction::NewTab(side));
                                                    ui.close();
                                                }
                                                if ui
                                                    .add_enabled(
                                                        !is_locked,
                                                        egui::Button::new("关闭标签页"),
                                                    )
                                                    .clicked()
                                                {
                                                    actions.push(PaneViewAction::FocusPane(side));
                                                    actions.push(PaneViewAction::CloseTab(side, idx));
                                                    ui.close();
                                                }
                                            });
                                            if !is_locked {
                                                let close_resp = ui
                                                    .add(
                                                        egui::Button::new(
                                                            icon_rich_text(Icon::X, 13.0)
                                                                .color(text_color),
                                                        )
                                                        .frame(false)
                                                        .min_size(egui::vec2(18.0, 18.0)),
                                                    )
                                                    .on_hover_text("Close tab (Cmd/Ctrl+W)");
                                                if close_resp.clicked() {
                                                    actions.push(PaneViewAction::FocusPane(side));
                                                    actions.push(PaneViewAction::CloseTab(side, idx));
                                                }
                                            }
                                        });
                                    });
                                if !selected && tab_frame.response.hovered() {
                                    ui.painter().rect_filled(
                                        tab_frame.response.rect,
                                        egui::CornerRadius::same(6),
                                        pal.ghost_btn_hover_bg,
                                    );
                                }
                            }
                        });
                    });

                if ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    Icon::Plus,
                    COMPACT_ICON_BUTTON_SIZE,
                    false,
                    true,
                )
                .on_hover_text("New tab (Cmd/Ctrl+T)")
                .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::NewTab(side));
                }
            });

            ui.add_space(2.0);
            let (tab_sep_rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            if ui.is_rect_visible(tab_sep_rect) {
                ui.painter().hline(
                    tab_sep_rect.x_range(),
                    tab_sep_rect.center().y,
                    egui::Stroke::new(1.0, pal.toolbar_divider),
                );
            }
            ui.add_space(3.0);

            let tab = pane.active_tab_mut();

            // Top navigation & path bar
            crate::ui::centered_row(ui, 28.0, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if ghost_icon_button(
                    ui,
                    cfg.theme_mode,
                    Icon::CornerLeftUp,
                    COMPACT_ICON_BUTTON_SIZE,
                    false,
                    true,
                )
                .on_hover_text("Parent directory (Backspace)")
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
                .on_hover_text("Refresh (Cmd/Ctrl+R)")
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
                .on_hover_text("Toggle hidden files (dotfiles)")
                .clicked()
                {
                    actions.push(PaneViewAction::FocusPane(side));
                    actions.push(PaneViewAction::ToggleHidden(side));
                }

                if tab.path_editing {
                    let mut output = crate::ui::centered_singleline(&mut tab.path_input)
                        .desired_width(ui.available_width())
                        .hint_text("Enter path (supports ~)...")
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
                    .on_hover_text("Edit path (Cmd/Ctrl+L)")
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
                                                for (idx, seg) in segments.iter().enumerate() {
                                                    if idx > 0 {
                                                        ui.add(
                                                            egui::Label::new(
                                                                icon_rich_text(
                                                                    Icon::ChevronRight,
                                                                    13.0,
                                                                )
                                                                .weak(),
                                                            )
                                                            .selectable(false),
                                                        );
                                                    }
                                                    let is_current = idx == last_idx;
                                                    let text = if is_current {
                                                        RichText::new(&seg.label)
                                                            .strong()
                                                            .color(pal.text_primary)
                                                    } else {
                                                        RichText::new(&seg.label)
                                                            .color(pal.text_secondary)
                                                    };
                                                    let resp = ui
                                                        .add(
                                                            egui::Button::new(text)
                                                                .min_size(egui::vec2(0.0, 18.0)),
                                                        )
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

            ui.add_space(4.0);

            // Reserve space for the bottom status footer.
            let footer_height = 22.0;
            let table_height = (ui.available_height() - footer_height - 4.0).max(60.0);

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), table_height),
                egui::Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_size(Vec2::new(ui.available_width(), table_height));
                    if !is_active {
                        ui.visuals_mut().selection.bg_fill = pal.inactive_selection_fill;
                        ui.visuals_mut().selection.stroke = Stroke::NONE;
                    }
                    let font_size = cfg.file_list_font_size.clamp(11.0, 24.0);
                    let icon_size = (font_size + 2.5).clamp(13.0, 26.0);
                    let row_height =
                        clamp_row_height((font_size + 12.0).max(DEFAULT_TABLE_ROW_HEIGHT));
                    ui.spacing_mut().interact_size.y = row_height;
                    let row_count = tab.visible_len();
                    let header_height = 24.0;
                    let body_height = (table_height - header_height - 4.0).max(0.0);
                    let min_filler_rows = (body_height / row_height).floor().max(0.0) as usize;
                    let total_rows = row_count.max(min_filler_rows);
                    let scroll_to = if tab.scroll_to_cursor {
                        tab.scroll_to_cursor = false;
                        Some(tab.cursor_index)
                    } else {
                        None
                    };

                    let (click_cmd, click_shift) =
                        ui.input(|i| (i.modifiers.command, i.modifiers.shift));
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
                        .sense(Sense::click())
                        .cell_layout(egui::Layout::left_to_right(Align::Center))
                        .column(Column::remainder().at_least(120.0))
                        .column(Column::exact(56.0).resizable(false))
                        .column(Column::initial(column_widths.size).at_least(50.0))
                        .column(Column::initial(column_widths.modified).at_least(80.0))
                        .min_scrolled_height(0.0);

                    if let Some(row_idx) = scroll_to
                        && row_count > 0
                    {
                        table = table.scroll_to_row(row_idx.min(row_count - 1), None);
                    }

                    let sort_order = tab.sort_order;
                    let cursor_index = tab.cursor_index;
                    let in_archive = tab.archive_location.is_some();
                    let mut pending_context_row: Option<usize> = None;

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

                                row.col(|ui| {
                                    centered_cell(
                                        ui,
                                        egui::Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(icon_colored(
                                                    item_icon,
                                                    icon_size,
                                                    text_color,
                                                ))
                                                .selectable(false),
                                            );
                                            let mut rt = RichText::new(&entry_name)
                                                .size(font_size)
                                                .color(text_color);
                                            if entry.is_dir {
                                                rt = rt.strong();
                                            }
                                            ui.add(
                                                egui::Label::new(rt).truncate().selectable(false),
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
                                        egui::Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&entry_modified)
                                                        .size(font_size)
                                                        .color(text_color),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        },
                                    );
                                });

                                let row_resp = row.response();

                                if row_resp.clicked() {
                                    actions.push(PaneViewAction::FocusPane(side));
                                    actions.push(PaneViewAction::SelectRow {
                                        side,
                                        row: row_idx,
                                        cmd_or_ctrl: click_cmd,
                                        shift: click_shift,
                                    });
                                }
                                if row_resp.double_clicked() {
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
                                                "返回上级目录 (Backspace)",
                                                side,
                                                &mut actions,
                                            );
                                            context_menu_action(
                                                ui,
                                                tab,
                                                opp_in_archive,
                                                AppAction::Refresh,
                                                "刷新当前目录 (Cmd/Ctrl+R)",
                                                side,
                                                &mut actions,
                                            );
                                            return;
                                        }

                                        if ui
                                            .button(icon_label_job(
                                                open_icon,
                                                16.0,
                                                "打开 (Enter)",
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
                                            "查看 (系统默认程序) (F4)",
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::QuickView,
                                            "预览窗口 (F3 / Ctrl+Q)",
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
                                                "提取到另一栏 (F5)"
                                            } else {
                                                "复制到另一栏 (F5)"
                                            },
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::Move,
                                            "移动到另一栏 (F6)",
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::Rename,
                                            "重命名 (F2)",
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::MultiRename,
                                            "正则批量重命名 (Cmd/Ctrl+M)",
                                            side,
                                            &mut actions,
                                        );
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::TrashDelete,
                                            "移入系统回收站 (F8 / Delete)",
                                            side,
                                            &mut actions,
                                        );
                                        ui.separator();
                                        context_menu_action(
                                            ui,
                                            tab,
                                            opp_in_archive,
                                            AppAction::CopySelectedPathsToClipboard,
                                            "复制路径",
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
                },
            );

            ui.separator();

            // Status footer
            let (selected_count, selected_bytes) = tab.selection_stats();
            ui.horizontal(|ui| {
                let status_text = if let Some(err) = &tab.error {
                    RichText::new(err).color(pal.error_color)
                } else if tab.is_loading {
                    RichText::new("Loading...")
                } else {
                    let count = tab.visible_len();
                    let base = if count == 1 {
                        "1 item".to_string()
                    } else {
                        format!("{count} items")
                    };
                    if selected_count > 0 {
                        RichText::new(format!(
                            "{base} | {selected_count} selected ({})",
                            format_bytes(selected_bytes)
                        ))
                    } else {
                        RichText::new(base)
                    }
                };
                ui.add(egui::Label::new(status_text).truncate());
            });
        });

    if is_active {
        let r = frame_resp.response.rect;
        let accent_bar = egui::Rect::from_min_max(
            egui::pos2(r.left() + 6.0, r.top()),
            egui::pos2(r.right() - 6.0, r.top() + 2.0),
        );
        ui.painter()
            .rect_filled(accent_bar, egui::CornerRadius::same(1), pal.active_border);
    }

    actions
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
    let label = if sort_order.column == column {
        let arrow = if sort_order.ascending { "▲" } else { "▼" };
        format!("{title} {arrow}")
    } else {
        title.to_string()
    };
    ui.add(egui::Button::new(RichText::new(label).strong()).frame(false))
        .clicked()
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
        return "<DIR>".to_string();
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

    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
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

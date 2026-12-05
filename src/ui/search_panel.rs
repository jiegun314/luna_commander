use crate::state::search::SearchState;
use crate::ui::pane_view::{format_bytes, format_modified};
use egui::{Align, Color32, Key, Modifiers, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use std::path::PathBuf;

/// Actions emitted by the bottom-docked search panel.
#[derive(Debug, Clone)]
pub enum SearchPanelAction {
    StartSearch,
    StopSearch,
    ClearResults,
    ClosePanel,
    UseActivePaneRoot,
    UseOppositePaneRoot,
    FocusResults,
    SelectRow(usize),
    JumpToResult { index: usize, opposite: bool },
}

/// Renders the bottom-docked recursive search panel.
pub fn render_search_panel(
    ui: &mut egui::Ui,
    search: &mut SearchState,
    active_dir: &std::path::Path,
    opposite_dir: &std::path::Path,
) -> Vec<SearchPanelAction> {
    let mut actions = Vec::new();
    let ctx = ui.ctx().clone();

    egui::Panel::bottom("luna_search_panel")
        .resizable(true)
        .default_size(230.0)
        .min_size(140.0)
        .show(ui, |ui| {
            let visuals = ui.visuals().clone();
            // Row 1: Root directory & quick root selectors
            crate::ui::centered_row(ui, 28.0, |ui| {
                ui.strong("Search");
                ui.label("Root:");
                let root_resp = ui.add(
                    crate::ui::centered_singleline(&mut search.root_dir_input)
                        .desired_width(280.0)
                        .hint_text("Directory to search..."),
                );
                if root_resp.gained_focus() {
                    search.results_focused = false;
                }
                if root_resp.has_focus()
                    && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
                {
                    actions.push(SearchPanelAction::StartSearch);
                }

                if ui
                    .small_button("Active Pane")
                    .on_hover_text(active_dir.to_string_lossy().as_ref())
                    .clicked()
                {
                    actions.push(SearchPanelAction::UseActivePaneRoot);
                }
                if ui
                    .small_button("Opposite Pane")
                    .on_hover_text(opposite_dir.to_string_lossy().as_ref())
                    .clicked()
                {
                    actions.push(SearchPanelAction::UseOppositePaneRoot);
                }

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Close (Esc)").clicked() {
                        actions.push(SearchPanelAction::ClosePanel);
                    }
                    if ui.small_button("Clear").clicked() {
                        actions.push(SearchPanelAction::ClearResults);
                    }
                });
            });

            // Row 2: Query input, options, Search/Stop button, and live status
            crate::ui::centered_row(ui, 28.0, |ui| {
                ui.label("Query:");
                let query_resp = ui.add(
                    crate::ui::centered_singleline(&mut search.query)
                        .desired_width(240.0)
                        .hint_text("Name or wildcard (*, ?)"),
                );

                if search.focus_query_requested {
                    query_resp.request_focus();
                    search.focus_query_requested = false;
                    search.results_focused = false;
                }
                if query_resp.gained_focus() {
                    search.results_focused = false;
                }
                if query_resp.has_focus() {
                    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                        actions.push(SearchPanelAction::StartSearch);
                    }
                    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                        ctx.memory_mut(|m| m.surrender_focus(query_resp.id));
                        actions.push(SearchPanelAction::FocusResults);
                    }
                }

                ui.toggle_value(&mut search.case_sensitive, "Aa")
                    .on_hover_text("Case sensitive");
                ui.toggle_value(&mut search.include_hidden, ".*")
                    .on_hover_text("Include hidden files");

                if search.is_running {
                    if ui.button("Stop").clicked() {
                        actions.push(SearchPanelAction::StopSearch);
                    }
                } else if ui.button("Search").clicked() {
                    actions.push(SearchPanelAction::StartSearch);
                }

                let status_label = if search.is_running {
                    format!(
                        "Scanning... ({} scanned, {} matched)",
                        search.scanned_count,
                        search.results.len()
                    )
                } else if search.hit_limit {
                    format!(
                        "Limit reached ({}) — {} scanned, {} matched",
                        search.max_results,
                        search.scanned_count,
                        search.results.len()
                    )
                } else if search.cancelled {
                    format!(
                        "Stopped — {} scanned, {} matched",
                        search.scanned_count,
                        search.results.len()
                    )
                } else {
                    format!(
                        "{} scanned, {} matched",
                        search.scanned_count,
                        search.results.len()
                    )
                };
                ui.weak(status_label);
            });

            ui.separator();

            // Row 3: Virtualized results table
            let row_count = search.results.len();
            let scroll_to = if search.scroll_to_selected {
                search.scroll_to_selected = false;
                search.selected_index
            } else {
                None
            };

            let mut table = TableBuilder::new(ui)
                .id_salt("search_results_table")
                .striped(true)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(egui::Layout::left_to_right(Align::Center))
                .column(Column::initial(180.0).at_least(100.0))
                .column(Column::initial(55.0).at_least(45.0))
                .column(Column::initial(80.0).at_least(60.0))
                .column(Column::initial(125.0).at_least(90.0))
                .column(Column::remainder().at_least(140.0))
                .min_scrolled_height(0.0);

            if let Some(row_idx) = scroll_to
                && row_count > 0
            {
                table = table.scroll_to_row(row_idx.min(row_count - 1), None);
            }

            let selected_index = search.selected_index;
            let results_focused = search.results_focused;

            table
                .header(20.0, |mut header| {
                    header.col(|ui| {
                        ui.strong("Name");
                    });
                    header.col(|ui| {
                        ui.strong("Type");
                    });
                    header.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.strong("Size");
                        });
                    });
                    header.col(|ui| {
                        ui.strong("Modified");
                    });
                    header.col(|ui| {
                        ui.strong("Path");
                    });
                })
                .body(|body| {
                    body.rows(24.0, row_count, |mut row| {
                        let row_idx = row.index();
                        let is_selected = selected_index == Some(row_idx);
                        row.set_selected(is_selected);

                        let Some(item) = search.results.get(row_idx) else {
                            return;
                        };
                        let type_label = if item.is_dir { "<DIR>" } else { "File" };
                        let size_label = item
                            .size
                            .map(format_bytes)
                            .unwrap_or_else(|| "-".to_string());
                        let mod_label = format_modified(item.modified);
                        let color = if is_selected && results_focused {
                            visuals.strong_text_color()
                        } else if item.is_dir {
                            Color32::from_rgb(130, 190, 255)
                        } else {
                            visuals.text_color()
                        };

                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&item.name).color(color))
                                    .truncate()
                                    .selectable(false),
                            );
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(RichText::new(type_label).color(color))
                                    .truncate()
                                    .selectable(false),
                            );
                        });
                        row.col(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(&size_label).color(color))
                                        .truncate()
                                        .selectable(false),
                                );
                            });
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&mod_label).color(color))
                                    .truncate()
                                    .selectable(false),
                            );
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.relative_path).color(color),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        });

                        let resp = row.response();

                        if resp.clicked() {
                            actions.push(SearchPanelAction::SelectRow(row_idx));
                        }
                        if resp.double_clicked() {
                            let opposite = ctx.input(|i| i.modifiers.shift);
                            actions.push(SearchPanelAction::JumpToResult {
                                index: row_idx,
                                opposite,
                            });
                        }
                    });
                });
        });

    actions
}

/// Validates and resolves the search root path from user input.
pub fn parse_search_root(input: &str, fallback: &std::path::Path) -> PathBuf {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        fallback.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

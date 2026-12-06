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

    let panel_frame = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin {
        left: 14,
        right: 14,
        top: 10,
        bottom: 8,
    });

    egui::Panel::bottom("luna_search_panel")
        .frame(panel_frame)
        .resizable(true)
        .default_size(240.0)
        .min_size(150.0)
        .show(ui, |ui| {
            let visuals = ui.visuals().clone();
            {
                let ui_style = ui.style_mut();
                ui_style.spacing.item_spacing = egui::vec2(8.0, 6.0);
                ui_style.spacing.button_padding = egui::vec2(12.0, 4.0);
                ui_style.visuals.widgets.inactive.expansion = 0.0;
                ui_style.visuals.widgets.hovered.expansion = 0.0;
                ui_style.visuals.widgets.active.expansion = 0.0;
            }
            // Row 1: Root directory & quick root selectors
            crate::ui::centered_row(ui, 30.0, |ui| {
                ui.strong("查找");
                ui.label("目录:");
                let root_resp = ui.add(
                    crate::ui::centered_singleline(&mut search.root_dir_input)
                        .desired_width(280.0)
                        .hint_text("输入要查找的目录路径..."),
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
                    .add(search_panel_button("当前面板"))
                    .on_hover_text(active_dir.to_string_lossy().as_ref())
                    .clicked()
                {
                    actions.push(SearchPanelAction::UseActivePaneRoot);
                }
                if ui
                    .add(search_panel_button("对侧面板"))
                    .on_hover_text(opposite_dir.to_string_lossy().as_ref())
                    .clicked()
                {
                    actions.push(SearchPanelAction::UseOppositePaneRoot);
                }

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(search_panel_button("关闭 (Esc)")).clicked() {
                        actions.push(SearchPanelAction::ClosePanel);
                    }
                    if ui.add(search_panel_button("清空")).clicked() {
                        actions.push(SearchPanelAction::ClearResults);
                    }
                });
            });

            ui.add_space(4.0);

            // Row 2: Query input, options, Search/Stop button, and live status
            crate::ui::centered_row(ui, 30.0, |ui| {
                ui.label("名称:");
                let query_resp = ui.add(
                    crate::ui::centered_singleline(&mut search.query)
                        .desired_width(240.0)
                        .hint_text("文件名或通配符 (*, ?)"),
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
                    .on_hover_text("区分大小写");
                ui.toggle_value(&mut search.include_hidden, ".*")
                    .on_hover_text("包含隐藏文件");

                if search.is_running {
                    if ui.add(search_panel_button("停止")).clicked() {
                        actions.push(SearchPanelAction::StopSearch);
                    }
                } else if ui.add(search_panel_button("查找")).clicked() {
                    actions.push(SearchPanelAction::StartSearch);
                }

                let status_label = if search.is_running {
                    format!(
                        "正在扫描...（已扫描 {} 项，匹配 {} 项）",
                        search.scanned_count,
                        search.results.len()
                    )
                } else if search.hit_limit {
                    format!(
                        "已达上限（{}）— 已扫描 {} 项，匹配 {} 项",
                        search.max_results,
                        search.scanned_count,
                        search.results.len()
                    )
                } else if search.cancelled {
                    format!(
                        "已停止 — 已扫描 {} 项，匹配 {} 项",
                        search.scanned_count,
                        search.results.len()
                    )
                } else {
                    format!(
                        "已扫描 {} 项，匹配 {} 项",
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
                .column(Column::remainder().at_least(180.0))
                .column(Column::initial(56.0).at_least(48.0))
                .column(Column::initial(84.0).at_least(60.0))
                .column(Column::initial(145.0).at_least(110.0))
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
                        ui.strong("名称");
                    });
                    header.col(|ui| {
                        ui.strong("类型");
                    });
                    header.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.strong("大小");
                        });
                    });
                    header.col(|ui| {
                        ui.strong("修改时间");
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
                        let type_label = if item.is_dir { "<目录>" } else { "文件" };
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
                                    .show_tooltip_when_elided(false)
                                    .selectable(false),
                            )
                            .on_hover_text(item.path.to_string_lossy().as_ref());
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

fn search_panel_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(label)
        .corner_radius(egui::CornerRadius::same(6))
        .min_size(egui::vec2(68.0, 24.0))
}

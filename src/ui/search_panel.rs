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
                ui.strong(crate::ui::i18n::t(ui.ctx(), "查找", "Search"));
                ui.label(crate::ui::i18n::t(ui.ctx(), "目录:", "In:"));
                let root_resp = ui.add(
                    crate::ui::centered_singleline(&mut search.root_dir_input)
                        .desired_width(280.0)
                        .hint_text(crate::ui::i18n::t(
                            ui.ctx(),
                            "输入要查找的目录路径...",
                            "Enter directory path to search...",
                        )),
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
                    .add(search_panel_button(crate::ui::i18n::t(ui.ctx(), "当前面板", "Active")))
                    .on_hover_text(active_dir.to_string_lossy().as_ref())
                    .clicked()
                {
                    actions.push(SearchPanelAction::UseActivePaneRoot);
                }
                if ui
                    .add(search_panel_button(crate::ui::i18n::t(ui.ctx(), "对侧面板", "Opposite")))
                    .on_hover_text(opposite_dir.to_string_lossy().as_ref())
                    .clicked()
                {
                    actions.push(SearchPanelAction::UseOppositePaneRoot);
                }

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(search_panel_button(crate::ui::i18n::t(ui.ctx(), "关闭 (Esc)", "Close (Esc)"))).clicked() {
                        actions.push(SearchPanelAction::ClosePanel);
                    }
                    if ui.add(search_panel_button(crate::ui::i18n::t(ui.ctx(), "清空", "Clear"))).clicked() {
                        actions.push(SearchPanelAction::ClearResults);
                    }
                });
            });

            ui.add_space(4.0);

            // Row 2: Query input, options, Search/Stop button, and live status
            crate::ui::centered_row(ui, 30.0, |ui| {
                ui.label(crate::ui::i18n::t(ui.ctx(), "名称:", "Name:"));
                let query_resp = ui.add(
                    crate::ui::centered_singleline(&mut search.query)
                        .desired_width(240.0)
                        .hint_text(crate::ui::i18n::t(
                            ui.ctx(),
                            "文件名或通配符 (*, ?)",
                            "File name or wildcard (*, ?)",
                        )),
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
                    .on_hover_text(crate::ui::i18n::t(ui.ctx(), "区分大小写", "Case sensitive"));
                ui.toggle_value(&mut search.include_hidden, ".*")
                    .on_hover_text(crate::ui::i18n::t(ui.ctx(), "包含隐藏文件", "Include hidden files"));

                if search.is_running {
                    if ui.add(search_panel_button(crate::ui::i18n::t(ui.ctx(), "停止", "Stop"))).clicked() {
                        actions.push(SearchPanelAction::StopSearch);
                    }
                } else if ui.add(search_panel_button(crate::ui::i18n::t(ui.ctx(), "查找", "Find"))).clicked() {
                    actions.push(SearchPanelAction::StartSearch);
                }

                let status_label = if search.is_running {
                    match crate::ui::i18n::current_language(ui.ctx()) {
                        crate::state::persist::Language::ZhCn => format!(
                            "正在扫描...（已扫描 {} 项，匹配 {} 项）",
                            search.scanned_count,
                            search.results.len()
                        ),
                        crate::state::persist::Language::EnUs => format!(
                            "Scanning... ({} scanned, {} matched)",
                            search.scanned_count,
                            search.results.len()
                        ),
                    }
                } else if search.hit_limit {
                    match crate::ui::i18n::current_language(ui.ctx()) {
                        crate::state::persist::Language::ZhCn => format!(
                            "已达上限（{}）— 已扫描 {} 项，匹配 {} 项",
                            search.max_results,
                            search.scanned_count,
                            search.results.len()
                        ),
                        crate::state::persist::Language::EnUs => format!(
                            "Limit reached ({}) — {} scanned, {} matched",
                            search.max_results,
                            search.scanned_count,
                            search.results.len()
                        ),
                    }
                } else if search.cancelled {
                    match crate::ui::i18n::current_language(ui.ctx()) {
                        crate::state::persist::Language::ZhCn => format!(
                            "已停止 — 已扫描 {} 项，匹配 {} 项",
                            search.scanned_count,
                            search.results.len()
                        ),
                        crate::state::persist::Language::EnUs => format!(
                            "Stopped — {} scanned, {} matched",
                            search.scanned_count,
                            search.results.len()
                        ),
                    }
                } else {
                    match crate::ui::i18n::current_language(ui.ctx()) {
                        crate::state::persist::Language::ZhCn => format!(
                            "已扫描 {} 项，匹配 {} 项",
                            search.scanned_count,
                            search.results.len()
                        ),
                        crate::state::persist::Language::EnUs => format!(
                            "{} scanned, {} matched",
                            search.scanned_count,
                            search.results.len()
                        ),
                    }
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

            let search_lang = crate::ui::i18n::current_language(ui.ctx());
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
                        ui.strong(crate::ui::i18n::t(ui.ctx(), "名称", "Name"));
                    });
                    header.col(|ui| {
                        ui.strong(crate::ui::i18n::t(ui.ctx(), "类型", "Type"));
                    });
                    header.col(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.strong(crate::ui::i18n::t(ui.ctx(), "大小", "Size"));
                        });
                    });
                    header.col(|ui| {
                        ui.strong(crate::ui::i18n::t(ui.ctx(), "修改时间", "Modified"));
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
                        let type_label = if item.is_dir {
                            crate::ui::i18n::tr(search_lang, "<目录>", "<DIR>")
                        } else {
                            crate::ui::i18n::tr(search_lang, "文件", "File")
                        };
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

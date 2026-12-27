use crate::state::actions::{can_execute_action, AppAction};
use crate::state::persist::ThemeMode;
use crate::state::AppState;
use crate::ui::i18n::tr;
use crate::ui::theme::palette_with_accent;

/// Renders the Total Commander-style bottom Function Key Bar (`F3`–`F8`).
///
/// Returns `Some(AppAction)` if an enabled button was clicked.
pub fn render_function_key_bar(
    ui: &mut egui::Ui,
    state: &AppState,
    text_input_focused: bool,
) -> Option<AppAction> {
    let mut triggered = None;
    let in_archive = state
        .active_pane()
        .active_tab()
        .archive_location
        .is_some();

    let lang = state.preferences.language;
    let items: [(AppAction, &str, &str, &str); 6] = [
        (
            AppAction::QuickView,
            "F3",
            tr(lang, "预览", "Preview"),
            tr(
                lang,
                "切换右侧预览窗口 (F3 / Fn+F3 / Ctrl+Q)",
                "Toggle Quick View / Preview panel (F3 / Fn+F3 / Ctrl+Q)",
            ),
        ),
        (
            AppAction::OpenExternal,
            "F4",
            tr(lang, "查看", "View"),
            tr(
                lang,
                "使用系统默认程序打开查看 (F4 / Fn+F4)",
                "Open with system default app (F4 / Fn+F4)",
            ),
        ),
        (
            AppAction::CopyOrExtract,
            "F5",
            if in_archive {
                tr(lang, "提取", "Extract")
            } else {
                tr(lang, "复制", "Copy")
            },
            if in_archive {
                tr(
                    lang,
                    "提取所选归档项到对侧面板 (F5 / Fn+F5)",
                    "Extract selected archive items to opposite pane (F5 / Fn+F5)",
                )
            } else {
                tr(
                    lang,
                    "复制所选项到对侧面板 (F5 / Fn+F5)",
                    "Copy selected items to opposite pane (F5 / Fn+F5)",
                )
            },
        ),
        (
            AppAction::Move,
            "F6",
            tr(lang, "移动", "Move"),
            tr(
                lang,
                "移动所选项到对侧面板 (F6 / Fn+F6)",
                "Move selected items to opposite pane (F6 / Fn+F6)",
            ),
        ),
        (
            AppAction::CreateDir,
            "F7",
            tr(lang, "新建文件夹", "New Folder"),
            tr(
                lang,
                "在当前面板新建文件夹 (F7 / Fn+F7)",
                "Create a new folder in active pane (F7 / Fn+F7)",
            ),
        ),
        (
            AppAction::TrashDelete,
            "F8",
            tr(lang, "删除", "Delete"),
            tr(
                lang,
                "将所选项移入系统回收站 (F8 / Delete)",
                "Move selected items to OS Trash / Recycle Bin (F8 / Delete)",
            ),
        ),
    ];

    let panel_frame = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin {
        left: 12,
        right: 12,
        top: 6,
        bottom: 6,
    });

    let pal = palette_with_accent(state.preferences.theme_mode, state.preferences.accent_color);
    let is_dark = state.preferences.theme_mode == ThemeMode::Dark;

    egui::Panel::bottom("function_key_bar")
        .frame(panel_frame)
        .resizable(false)
        .exact_size(38.0)
        .show(ui, |ui| {
            let s = ui.style_mut();
            s.spacing.item_spacing.x = 8.0;
            s.spacing.item_spacing.y = 0.0;
            s.spacing.button_padding = egui::vec2(8.0, 2.0);
            s.visuals.widgets.noninteractive.expansion = 0.0;
            s.visuals.widgets.inactive.expansion = 0.0;
            s.visuals.widgets.hovered.expansion = 0.0;
            s.visuals.widgets.active.expansion = 0.0;
            s.visuals.widgets.open.expansion = 0.0;

            let btn_height = 26.0;
            ui.columns(items.len(), |cols| {
                for (idx, (action, key_label, action_label, tooltip)) in items.iter().enumerate() {
                    let enabled = can_execute_action(state, *action, text_input_focused);
                    let is_delete = *action == AppAction::TrashDelete;
                    cols[idx].set_min_height(btn_height);
                    cols[idx].set_max_height(btn_height);
                    let col_w = cols[idx].available_width();
                    let btn_size = egui::vec2(col_w, btn_height);

                    let (rect, resp) = cols[idx].allocate_exact_size(
                        btn_size,
                        if enabled {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        },
                    );
                    let resp = if enabled {
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    } else {
                        resp
                    }
                    .on_hover_text(*tooltip);

                    if cols[idx].is_rect_visible(rect) {
                        let hovered = enabled && resp.hovered();
                        let pressed = enabled && resp.is_pointer_button_down_on();
                        let (fill, stroke, key_fg, text_fg) = if is_delete {
                            let base = pal.error_color;
                            if !enabled {
                                (
                                    if is_dark {
                                        egui::Color32::from_white_alpha(8)
                                    } else {
                                        egui::Color32::from_black_alpha(5)
                                    },
                                    egui::Stroke::new(0.5, pal.toolbar_divider),
                                    pal.text_secondary.gamma_multiply(0.4),
                                    base.gamma_multiply(0.45),
                                )
                            } else if pressed {
                                (
                                    base.gamma_multiply(0.95),
                                    egui::Stroke::new(1.0, base),
                                    egui::Color32::WHITE.gamma_multiply(0.85),
                                    egui::Color32::WHITE,
                                )
                            } else if hovered {
                                (
                                    base.gamma_multiply(0.88),
                                    egui::Stroke::new(1.0, pal.danger_hover),
                                    egui::Color32::WHITE.gamma_multiply(0.85),
                                    egui::Color32::WHITE,
                                )
                            } else {
                                (
                                    if is_dark {
                                        egui::Color32::from_white_alpha(12)
                                    } else {
                                        egui::Color32::from_black_alpha(6)
                                    },
                                    egui::Stroke::new(0.5, base.gamma_multiply(0.35)),
                                    pal.text_secondary,
                                    if is_dark { pal.danger_hover } else { base },
                                )
                            }
                        } else if !enabled {
                            (
                                if is_dark {
                                    egui::Color32::from_white_alpha(6)
                                } else {
                                    egui::Color32::from_black_alpha(4)
                                },
                                egui::Stroke::new(0.5, pal.toolbar_divider),
                                pal.text_secondary.gamma_multiply(0.4),
                                pal.text_secondary.gamma_multiply(0.45),
                            )
                        } else if pressed {
                            (
                                if is_dark {
                                    egui::Color32::from_white_alpha(28)
                                } else {
                                    egui::Color32::from_black_alpha(18)
                                },
                                egui::Stroke::new(0.5, pal.toolbar_divider),
                                pal.text_secondary,
                                pal.text_primary,
                            )
                        } else if hovered {
                            (
                                if is_dark {
                                    egui::Color32::from_white_alpha(20)
                                } else {
                                    egui::Color32::from_black_alpha(12)
                                },
                                egui::Stroke::new(0.5, pal.toolbar_divider),
                                pal.text_secondary,
                                pal.text_primary,
                            )
                        } else {
                            (
                                if is_dark {
                                    egui::Color32::from_white_alpha(12)
                                } else {
                                    egui::Color32::from_black_alpha(6)
                                },
                                egui::Stroke::new(0.5, pal.toolbar_divider),
                                pal.text_secondary,
                                pal.text_primary,
                            )
                        };

                        let painter = cols[idx].painter();
                        painter.rect(
                            rect,
                            egui::CornerRadius::same(6),
                            fill,
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                        let key_galley = painter.layout_no_wrap(
                            (*key_label).to_string(),
                            egui::FontId::proportional(11.0),
                            key_fg,
                        );
                        let text_galley = painter.layout_no_wrap(
                            (*action_label).to_string(),
                            egui::FontId::proportional(12.5),
                            text_fg,
                        );
                        let gap = 5.0;
                        let total_w = key_galley.size().x + gap + text_galley.size().x;
                        let start_x = rect.center().x - total_w * 0.5;
                        let key_cy = crate::ui::icons::text_optical_center_y(
                            &cols[idx],
                            egui::FontId::proportional(11.0),
                            key_label,
                        );
                        let text_cy = crate::ui::icons::text_optical_center_y(
                            &cols[idx],
                            egui::FontId::proportional(12.5),
                            action_label,
                        );
                        painter.galley(
                            egui::pos2(start_x, rect.center().y - key_cy),
                            key_galley,
                            key_fg,
                        );
                        painter.galley(
                            egui::pos2(start_x + total_w - text_galley.size().x, rect.center().y - text_cy),
                            text_galley,
                            text_fg,
                        );
                    }

                    if resp.clicked() {
                        triggered = Some(*action);
                    }
                }
            });
        });

    triggered
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::build_font_definitions;
    use std::path::PathBuf;

    #[test]
    fn function_key_bar_height_does_not_jitter_on_delete_hover() {
        let ctx = egui::Context::default();
        ctx.set_fonts(build_font_definitions(&[]));
        let state = AppState::new(PathBuf::from("/tmp"), PathBuf::from("/tmp"));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));

        let mut bar_heights = Vec::new();
        let mut delete_pos = egui::pos2(1180.0, 781.0);

        for (frame_idx, pointer) in [
            None,
            Some(egui::pos2(1180.0, 781.0)),
            Some(egui::pos2(1180.0, 781.0)),
            Some(egui::pos2(600.0, 400.0)),
        ]
        .into_iter()
        .enumerate()
        {
            let events = pointer
                .map(|p| vec![egui::Event::PointerMoved(p)])
                .unwrap_or_default();
            let mut bar_rect = egui::Rect::NOTHING;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame_idx as f64 * 0.016),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = render_function_key_bar(ui, &state, false);
                    bar_rect = egui::containers::panel::PanelState::load(
                        ui,
                        ui.scope_id().with("function_key_bar"),
                    )
                    .map(|s| s.outer_rect)
                    .unwrap_or(egui::Rect::NOTHING);
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label("panes");
                    });
                },
            );
            out.textures_delta.clear();

            assert!(bar_rect.is_positive(), "function_key_bar PanelState");
            let rect = bar_rect;
            bar_heights.push(rect.height());
            delete_pos = egui::pos2(rect.right() - 80.0, rect.center().y);
        }

        // Also hover at the exact computed center of the delete button.
        for frame_idx in 4..6 {
            let mut bar_rect = egui::Rect::NOTHING;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(frame_idx as f64 * 0.016),
                    events: vec![egui::Event::PointerMoved(delete_pos)],
                    ..Default::default()
                },
                |ui| {
                    let _ = render_function_key_bar(ui, &state, false);
                    bar_rect = egui::containers::panel::PanelState::load(
                        ui,
                        ui.scope_id().with("function_key_bar"),
                    )
                    .map(|s| s.outer_rect)
                    .unwrap_or(egui::Rect::NOTHING);
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label("panes");
                    });
                },
            );
            out.textures_delta.clear();
            assert!(bar_rect.is_positive(), "function_key_bar PanelState");
            bar_heights.push(bar_rect.height());
        }

        let first = bar_heights[0];
        for (i, h) in bar_heights.iter().enumerate() {
            assert!(
                (*h - first).abs() < 0.01,
                "frame {i}: function_key_bar height jittered ({first} vs {h}), all={bar_heights:?}"
            );
        }
    }
}

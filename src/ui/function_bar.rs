use crate::state::actions::{can_execute_action, AppAction};
use crate::state::AppState;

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

    let items: [(AppAction, &str, &str); 6] = [
        (
            AppAction::QuickView,
            "F3 预览",
            "切换右侧预览窗口 (F3 / Fn+F3 / Ctrl+Q)",
        ),
        (
            AppAction::OpenExternal,
            "F4 查看",
            "使用系统默认程序打开查看 (F4 / Fn+F4)",
        ),
        (
            AppAction::CopyOrExtract,
            if in_archive { "F5 提取" } else { "F5 复制" },
            if in_archive {
                "Extract selected archive items to opposite pane (F5 / Fn+F5)"
            } else {
                "Copy selected items to opposite pane (F5 / Fn+F5)"
            },
        ),
        (
            AppAction::Move,
            "F6 移动",
            "Move selected items to opposite pane (F6 / Fn+F6)",
        ),
        (
            AppAction::CreateDir,
            "F7 新建文件夹",
            "Create a new folder in active pane (F7 / Fn+F7)",
        ),
        (
            AppAction::TrashDelete,
            "F8 删除",
            "Move selected items to OS Trash / Recycle Bin (F8 / Delete)",
        ),
    ];

    let panel_frame = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin {
        left: 12,
        right: 12,
        top: 6,
        bottom: 6,
    });

    egui::Panel::bottom("function_key_bar")
        .frame(panel_frame)
        .resizable(false)
        .exact_size(38.0)
        .show(ui, |ui| {
            let s = ui.style_mut();
            s.spacing.item_spacing.x = 8.0;
            s.visuals.widgets.inactive.expansion = 0.0;
            s.visuals.widgets.hovered.expansion = 0.0;
            s.visuals.widgets.active.expansion = 0.0;

            ui.columns(items.len(), |cols| {
                for (idx, (action, label, tooltip)) in items.iter().enumerate() {
                    let enabled = can_execute_action(state, *action, text_input_focused);
                    cols[idx].centered_and_justified(|ui| {
                        let btn =
                            egui::Button::new(*label).corner_radius(egui::CornerRadius::same(5));
                        if ui
                            .add_enabled(enabled, btn)
                            .on_hover_text(*tooltip)
                            .clicked()
                        {
                            triggered = Some(*action);
                        }
                    });
                }
            });
        });

    triggered
}

use crate::io::platform::SidebarEntry;
use crate::state::actions::AppAction;
use crate::state::persist::ThemeMode;
use crate::state::AppState;
use crate::ui::icons::{add_square_icon_button, icon_colored_label_job, icon_label_job};
use crate::ui::theme::palette_with_accent;
use egui::Align;
use lucide_icons::Icon;
use std::path::{Path, PathBuf};

/// Actions emitted by the collapsible left navigation sidebar.
#[derive(Debug, Clone)]
pub enum SidebarAction {
    Navigate { path: PathBuf, opposite: bool },
    ToggleSidebar,
    App(AppAction),
}

/// Renders the collapsible left navigation sidebar ("导航").
pub fn render_sidebar(ui: &mut egui::Ui, state: &mut AppState) -> Vec<SidebarAction> {
    let mut actions = Vec::new();
    let pal = palette_with_accent(
        state.preferences.theme_mode,
        state.preferences.accent_color,
    );
    let active_tab = state.active_pane().active_tab();
    let active_path: Option<PathBuf> = if active_tab.archive_location.is_none() {
        Some(active_tab.current_path.clone())
    } else {
        None
    };

    if !state.preferences.sidebar_open {
        egui::Panel::left("luna_nav_sidebar_collapsed")
            .resizable(false)
            .exact_size(28.0)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    if add_square_icon_button(ui, Icon::ChevronRight, false, true)
                        .on_hover_text("展开导航栏")
                        .clicked()
                    {
                        actions.push(SidebarAction::ToggleSidebar);
                    }
                });
            });
        return actions;
    }

    let modal_open = state.modal.is_some();

    egui::Panel::left("luna_nav_sidebar")
        .resizable(true)
        .default_size(190.0)
        .min_size(150.0)
        .max_size(300.0)
        .show(ui, |ui| {
            // Header: icon + "导航" + collapse button "<" (vertically centered between top edge and divider)
            ui.add_space(2.0);
            let (header_rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
            if ui.is_rect_visible(header_rect) {
                let cy = header_rect.center().y;
                let compass_galley = ui.painter().layout_no_wrap(
                    Icon::Compass.unicode().to_string(),
                    egui::FontId::new(16.5, crate::ui::icons::lucide_family()),
                    pal.text_primary,
                );
                let title_galley = ui.painter().layout_no_wrap(
                    "导航".to_string(),
                    egui::FontId::new(14.5, egui::FontFamily::Proportional),
                    pal.text_primary,
                );
                let icon_x = header_rect.left() + 2.0;
                let icon_y = cy - compass_galley.size().y * 0.5 + 1.0;
                ui.painter().galley(
                    egui::pos2(icon_x, icon_y),
                    compass_galley.clone(),
                    pal.text_primary,
                );
                let text_x = icon_x + compass_galley.size().x + 6.0;
                let text_y = cy - title_galley.size().y * 0.5 + 1.0;
                ui.painter()
                    .galley(egui::pos2(text_x, text_y), title_galley, pal.text_primary);

                let btn_rect = egui::Rect::from_center_size(
                    egui::pos2(header_rect.right() - 13.0, cy),
                    egui::vec2(26.0, 26.0),
                );
                let clicked = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(btn_rect), |ui| {
                        add_square_icon_button(ui, Icon::ChevronLeft, false, true)
                            .on_hover_text("折叠导航栏")
                            .clicked()
                    })
                    .inner;
                if clicked {
                    actions.push(SidebarAction::ToggleSidebar);
                }
            }
            ui.add_space(2.0);
            let (sep_rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            if ui.is_rect_visible(sep_rect) {
                ui.painter().hline(
                    sep_rect.x_range(),
                    sep_rect.center().y,
                    egui::Stroke::new(1.0, pal.toolbar_divider),
                );
            }
            ui.add_space(2.0);

            let footer_height = 96.0;
            let scroll_height = (ui.available_height() - footer_height).max(80.0);

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), scroll_height),
                egui::Layout::top_down(Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("sidebar_scroll")
                        .show(ui, |ui| {
                            render_section(
                                ui,
                                "快捷导航",
                                &mut state.sidebar.quick_expanded,
                                &state.sidebar.sections.quick_access,
                                active_path.as_deref(),
                                modal_open,
                                pal.dir_color,
                                &mut actions,
                            );
                            ui.add_space(4.0);
                            render_section(
                                ui,
                                "个人收藏",
                                &mut state.sidebar.favorites_expanded,
                                &state.sidebar.sections.favorites,
                                active_path.as_deref(),
                                modal_open,
                                pal.dir_color,
                                &mut actions,
                            );
                            ui.add_space(4.0);
                            render_section(
                                ui,
                                "位置",
                                &mut state.sidebar.locations_expanded,
                                &state.sidebar.sections.locations,
                                active_path.as_deref(),
                                modal_open,
                                pal.dir_color,
                                &mut actions,
                            );
                        });
                },
            );

            ui.separator();

            // Bottom pinned utility links
            let theme_icon = match state.preferences.theme_mode {
                ThemeMode::Dark => Icon::Sun,
                ThemeMode::Light => Icon::Moon,
            };
            if ui
                .add_enabled(
                    !modal_open,
                    egui::Button::new(icon_label_job(theme_icon, 16.0, "切换主题", 13.5))
                        .frame(false),
                )
                .clicked()
            {
                actions.push(SidebarAction::App(AppAction::ToggleTheme));
            }
            if ui
                .add_enabled(
                    !modal_open,
                    egui::Button::new(icon_label_job(Icon::Keyboard, 16.0, "快捷键速查", 13.5))
                        .frame(false),
                )
                .clicked()
            {
                actions.push(SidebarAction::App(AppAction::OpenShortcutsHelp));
            }
            if ui
                .add_enabled(
                    !modal_open,
                    egui::Button::new(icon_label_job(Icon::Info, 16.0, "关于", 13.5))
                        .frame(false),
                )
                .clicked()
            {
                actions.push(SidebarAction::App(AppAction::OpenAbout));
            }
        });

    actions
}

#[allow(clippy::too_many_arguments)]
fn render_section(
    ui: &mut egui::Ui,
    title: &str,
    expanded: &mut bool,
    entries: &[SidebarEntry],
    active_path: Option<&Path>,
    modal_open: bool,
    accent: egui::Color32,
    actions: &mut Vec<SidebarAction>,
) {
    let arrow_icon = if *expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    if ui
        .add(
            egui::Button::new(icon_label_job(arrow_icon, 14.0, title, 12.5)).frame(false),
        )
        .clicked()
    {
        *expanded = !*expanded;
    }

    if !*expanded {
        return;
    }

    let shift_held = ui.input(|i| i.modifiers.shift);
    for entry in entries {
        let is_current = active_path == Some(entry.path.as_path());
        let icon = match entry.badge {
            "H" => Icon::Home,
            "/" => Icon::Monitor,
            "C" => Icon::Cloud,
            "A" => Icon::AppWindow,
            "V" => Icon::HardDrive,
            "⚙" => Icon::Settings,
            _ => Icon::Folder,
        };
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let job = icon_colored_label_job(icon, 16.5, accent, &entry.label, 14.0);
            let resp = ui
                .add_enabled(!modal_open, egui::Button::selectable(is_current, job))
                .on_hover_text(format!(
                    "{}\n(点击在当前栏打开，Shift+点击在对侧栏打开)",
                    entry.path.display()
                ));
            if resp.clicked() {
                actions.push(SidebarAction::Navigate {
                    path: entry.path.clone(),
                    opposite: shift_held,
                });
            }
        });
    }
}

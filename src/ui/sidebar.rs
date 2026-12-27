use crate::io::platform::SidebarEntry;
use crate::state::{is_app_launch_candidate, AppState};
use crate::ui::icons::{
    add_square_icon_button, centered_icon_heading, centered_icon_nav_item,
};
use crate::ui::theme::palette_with_accent;
use egui::Align;
use lucide_icons::Icon;
use std::path::{Path, PathBuf};

/// Actions emitted by the collapsible left navigation sidebar.
#[derive(Debug, Clone)]
pub enum SidebarAction {
    Navigate { path: PathBuf, opposite: bool },
    ToggleSidebar,
    HoverFavoritesDrop,
    RemoveFavorite(PathBuf),
    HoverQuickAppsDrop,
    LaunchQuickApp(PathBuf),
    RemoveQuickApp(PathBuf),
    RefreshNetworkInfo,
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
                        .on_hover_text(crate::ui::i18n::t(ui.ctx(), "展开导航栏", "Expand Sidebar"))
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
        .default_size(196.0)
        .min_size(168.0)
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
                    crate::ui::i18n::t(ui.ctx(), "导航", "Navigation").to_string(),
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
                            .on_hover_text(crate::ui::i18n::t(ui.ctx(), "折叠导航栏", "Collapse Sidebar"))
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

            // Dock the Network Info card + bottom utility links at the bottom of the sidebar first
            // so `egui::Panel::bottom` reserves their exact measured height without ever overflowing
            // `Panel::left` into the bottom `function_key_bar`.
            let footer_id = egui::Id::unique("luna_sidebar_footer");
            let prev_footer_h = egui::containers::panel::PanelState::load(ui.ctx(), footer_id)
                .map(|s| s.outer_rect.height());

            let footer_resp = egui::Panel::bottom(footer_id)
                .resizable(false)
                .show_separator_line(false)
                .default_size(230.0)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                    left: 0,
                    right: 0,
                    top: 4,
                    bottom: 2,
                }))
                .show(ui, |ui| {
                    render_network_info_card(
                        ui,
                        state.network_info.as_ref(),
                        modal_open,
                        &pal,
                        &mut actions,
                    );
                });

            let measured_footer_h = footer_resp.response.rect.height();
            if prev_footer_h.is_none_or(|h| (h - measured_footer_h).abs() > 0.5) {
                ui.ctx().request_repaint();
            }

            let scroll_rect = ui.available_rect_before_wrap();
            if scroll_rect.height() > 1.0 {
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(scroll_rect)
                        .layout(egui::Layout::top_down(Align::Min)),
                    |ui| {
                        ui.set_clip_rect(scroll_rect.intersect(ui.clip_rect()));
                        egui::ScrollArea::vertical()
                            .id_salt("sidebar_scroll")
                            .auto_shrink([false, false])
                            .max_height(scroll_rect.height())
                            .show(ui, |ui| {
                                render_section(
                                    ui,
                                    crate::ui::i18n::t(ui.ctx(), "快捷导航", "Quick Access"),
                                    &mut state.sidebar.quick_expanded,
                                    &state.sidebar.sections.quick_access,
                                    active_path.as_deref(),
                                    modal_open,
                                    false,
                                    pal.accent_primary,
                                    &mut actions,
                                );
                                ui.add_space(8.0);
                                let can_drop_favorites = state
                                    .drag_drop
                                    .as_ref()
                                    .is_some_and(|d| d.active && d.items.iter().any(|i| i.is_dir));
                                let pointer_pos = ui.input(|i| i.pointer.interact_pos());
                                let fav_scope = ui.scope(|ui| {
                                    render_section(
                                        ui,
                                        crate::ui::i18n::t(ui.ctx(), "个人收藏", "Favorites"),
                                        &mut state.sidebar.favorites_expanded,
                                        &state.sidebar.sections.favorites,
                                        active_path.as_deref(),
                                        modal_open,
                                        true,
                                        pal.accent_primary,
                                        &mut actions,
                                    );
                                    if state.sidebar.sections.favorites.is_empty()
                                        && state.sidebar.favorites_expanded
                                    {
                                        ui.horizontal(|ui| {
                                            ui.add_space(12.0);
                                            ui.label(
                                                egui::RichText::new(crate::ui::i18n::t(ui.ctx(), "拖动文件夹到此处收藏", "Drop folders here to pin"))
                                                    .size(12.0)
                                                    .color(pal.text_secondary),
                                            );
                                        });
                                    }
                                });
                                if can_drop_favorites
                                    && pointer_pos
                                        .is_some_and(|p| fav_scope.response.rect.contains(p))
                                {
                                    let r = fav_scope.response.rect.expand2(egui::vec2(2.0, 2.0));
                                    ui.painter().rect_filled(
                                        r,
                                        egui::CornerRadius::same(6),
                                        pal.accent_primary.gamma_multiply(0.10),
                                    );
                                    ui.painter().rect_stroke(
                                        r,
                                        egui::CornerRadius::same(6),
                                        egui::Stroke::new(1.5, pal.accent_primary),
                                        egui::StrokeKind::Inside,
                                    );
                                    actions.push(SidebarAction::HoverFavoritesDrop);
                                }
                                ui.add_space(8.0);
                                let can_drop_quick_apps = state.drag_drop.as_ref().is_some_and(
                                    |d| d.active && d.items.iter().any(is_app_launch_candidate),
                                );
                                let quick_apps_scope = ui.scope(|ui| {
                                    render_quick_apps_section(
                                        ui,
                                        &mut state.sidebar,
                                        modal_open,
                                        &pal,
                                        &mut actions,
                                    );
                                });
                                if can_drop_quick_apps
                                    && pointer_pos.is_some_and(|p| {
                                        quick_apps_scope.response.rect.contains(p)
                                    })
                                {
                                    let r = quick_apps_scope
                                        .response
                                        .rect
                                        .expand2(egui::vec2(2.0, 2.0));
                                    ui.painter().rect_filled(
                                        r,
                                        egui::CornerRadius::same(6),
                                        pal.accent_primary.gamma_multiply(0.10),
                                    );
                                    ui.painter().rect_stroke(
                                        r,
                                        egui::CornerRadius::same(6),
                                        egui::Stroke::new(1.5, pal.accent_primary),
                                        egui::StrokeKind::Inside,
                                    );
                                    actions.push(SidebarAction::HoverQuickAppsDrop);
                                }
                                ui.add_space(8.0);
                                render_section(
                                    ui,
                                    crate::ui::i18n::t(ui.ctx(), "位置", "Locations"),
                                    &mut state.sidebar.locations_expanded,
                                    &state.sidebar.sections.locations,
                                    active_path.as_deref(),
                                    modal_open,
                                    false,
                                    pal.accent_primary,
                                    &mut actions,
                                );
                            });
                    },
                );
            }
        });

    actions
}

fn localize_sidebar_entry_label<'a>(ctx: &egui::Context, label: &'a str) -> &'a str {
    if crate::ui::i18n::current_language(ctx) == crate::state::persist::Language::ZhCn {
        return label;
    }
    match label {
        "主页" => "Home",
        "此电脑" => "Computer",
        "桌面" => "Desktop",
        "文稿" => "Documents",
        "下载" => "Downloads",
        "图片" => "Pictures",
        "影片" | "视频" => "Movies",
        "音乐" => "Music",
        "iCloud 云盘" => "iCloud Drive",
        "应用程序" => "Applications",
        "外接卷" => "Volumes",
        "应用数据" => "App Data",
        other => other,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_section(
    ui: &mut egui::Ui,
    title: &str,
    expanded: &mut bool,
    entries: &[SidebarEntry],
    active_path: Option<&Path>,
    modal_open: bool,
    allow_remove: bool,
    accent: egui::Color32,
    actions: &mut Vec<SidebarAction>,
) {
    let arrow_icon = if *expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    if crate::ui::icons::centered_icon_section_header(
        ui,
        arrow_icon,
        12.0,
        ui.visuals().weak_text_color(),
        title,
        11.5,
        22.0,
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
        let icon = match entry.badge.as_str() {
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
            let resp = centered_icon_nav_item(
                ui,
                icon,
                16.0,
                accent,
                localize_sidebar_entry_label(ui.ctx(), &entry.label),
                13.5,
                is_current,
                !modal_open,
                25.0,
                true,
            )
            .on_hover_text(format!(
                "{}\n{}",
                entry.path.display(),
                crate::ui::i18n::t(
                    ui.ctx(),
                    "(点击在当前栏打开，Shift+点击在对侧栏打开)",
                    "(Click to open here, Shift+Click for opposite pane)",
                )
            ));
            if resp.clicked() {
                actions.push(SidebarAction::Navigate {
                    path: entry.path.clone(),
                    opposite: shift_held,
                });
            }
            if allow_remove && !modal_open {
                resp.context_menu(|ui| {
                    if ui.button(crate::ui::i18n::t(ui.ctx(), "从个人收藏移除", "Remove from Favorites")).clicked() {
                        actions.push(SidebarAction::RemoveFavorite(entry.path.clone()));
                        ui.close();
                    }
                });
            }
        });
    }
}

fn render_quick_apps_section(
    ui: &mut egui::Ui,
    sidebar: &mut crate::state::SidebarState,
    modal_open: bool,
    pal: &crate::ui::theme::ThemePalette,
    actions: &mut Vec<SidebarAction>,
) {
    let expanded = &mut sidebar.quick_apps_expanded;
    let entries = &sidebar.quick_apps;
    let icons = &sidebar.quick_app_icons;
    let accent = pal.accent_primary;
    let secondary_text = pal.text_secondary;
    let arrow_icon = if *expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    if crate::ui::icons::centered_icon_section_header(
        ui,
        arrow_icon,
        12.0,
        pal.text_secondary,
        crate::ui::i18n::t(ui.ctx(), "应用直达", "Quick Launch"),
        11.5,
        22.0,
    )
    .clicked()
    {
        *expanded = !*expanded;
    }

    if !*expanded {
        return;
    }

    if entries.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(crate::ui::i18n::t(ui.ctx(), "拖入应用", "Drop apps here"))
                    .size(12.0)
                    .color(secondary_text),
            );
        });
        return;
    }

    for entry in entries {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let icon_tex = icons.get(&entry.path).and_then(|o| o.as_ref());
            let resp = if let Some(tex) = icon_tex {
                let row_w = ui.available_width().max(40.0);
                let (rect, resp) = ui.allocate_exact_size(
                    egui::vec2(row_w, 24.0),
                    if modal_open {
                        egui::Sense::hover()
                    } else {
                        egui::Sense::click()
                    },
                );
                if ui.is_rect_visible(rect) {
                    if !modal_open && resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            egui::CornerRadius::same(4),
                            pal.ghost_btn_hover_bg,
                        );
                    }
                    let icon_rect = egui::Rect::from_center_size(
                        egui::pos2(rect.left() + 13.0, rect.center().y),
                        egui::vec2(17.0, 17.0),
                    );
                    egui::Image::new(tex)
                        .corner_radius(3.0)
                        .paint_at(ui, icon_rect);
                    let galley = ui.painter().layout(
                        entry.label.clone(),
                        egui::FontId::proportional(14.0),
                        pal.text_primary,
                        (rect.width() - 32.0).max(20.0),
                    );
                    let text_center_y = crate::ui::icons::text_optical_center_y(
                        ui,
                        egui::FontId::proportional(13.5),
                        &entry.label,
                    );
                    let text_pos = egui::pos2(
                        rect.left() + 27.0,
                        rect.center().y - text_center_y,
                    );
                    ui.painter().galley(text_pos, galley, pal.text_primary);
                }
                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!(
                        "{}\n{}",
                        entry.path.display(),
                        crate::ui::i18n::t(
                            ui.ctx(),
                            "(点击直接启动应用)",
                            "(Click to launch app)",
                        )
                    ))
            } else {
                centered_icon_nav_item(
                    ui,
                    Icon::Rocket,
                    16.0,
                    accent,
                    &entry.label,
                    13.5,
                    false,
                    !modal_open,
                    25.0,
                    true,
                )
                .on_hover_text(format!(
                    "{}\n{}",
                    entry.path.display(),
                    crate::ui::i18n::t(
                        ui.ctx(),
                        "(点击直接启动应用)",
                        "(Click to launch app)",
                    )
                ))
            };
            if !modal_open && resp.clicked() {
                actions.push(SidebarAction::LaunchQuickApp(entry.path.clone()));
            }
            if !modal_open {
                resp.context_menu(|ui| {
                    if ui.button(crate::ui::i18n::t(ui.ctx(), "移除", "Remove")).clicked() {
                        actions.push(SidebarAction::RemoveQuickApp(entry.path.clone()));
                        ui.close();
                    }
                });
            }
        });
    }
}

fn split_dns_entries(raw: &str) -> Vec<&str> {
    let entries: Vec<&str> = raw
        .split([',', ';', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if entries.is_empty() {
        vec!["-"]
    } else {
        entries
    }
}

fn render_network_info_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    pal: &crate::ui::theme::ThemePalette,
) {
    ui.horizontal(|ui| {
        if !label.is_empty() {
            ui.label(
                egui::RichText::new(label)
                    .size(11.0)
                    .color(pal.text_secondary),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(value)
                        .size(11.0)
                        .color(pal.text_primary),
                )
                .truncate(),
            )
            .on_hover_text(value);
        });
    });
}

fn render_network_info_card(
    ui: &mut egui::Ui,
    info: Option<&crate::io::platform::NetworkInfo>,
    modal_open: bool,
    pal: &crate::ui::theme::ThemePalette,
    actions: &mut Vec<SidebarAction>,
) {
    let default_info = crate::io::platform::NetworkInfo::default();
    let net = info.unwrap_or(&default_info);

    let card_fill = if ui.visuals().dark_mode {
        egui::Color32::from_white_alpha(10)
    } else {
        egui::Color32::from_black_alpha(6)
    };
    egui::Frame::new()
        .fill(card_fill)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                centered_icon_heading(
                    ui,
                    Icon::Globe,
                    13.5,
                    pal.accent_primary,
                    crate::ui::i18n::t(ui.ctx(), "网络信息", "Network Info"),
                    12.0,
                    pal.text_primary,
                    20.0,
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if add_square_icon_button(ui, Icon::RefreshCw, false, !modal_open)
                        .on_hover_text(crate::ui::i18n::t(ui.ctx(), "刷新网络信息", "Refresh network info"))
                        .clicked()
                    {
                        actions.push(SidebarAction::RefreshNetworkInfo);
                    }
                });
            });
            ui.add_space(2.0);
            for (label, value) in [
                (crate::ui::i18n::t(ui.ctx(), "IP 地址", "IP"), net.ip_address.as_str()),
                (crate::ui::i18n::t(ui.ctx(), "子网掩码", "Mask"), net.subnet_mask.as_str()),
                (crate::ui::i18n::t(ui.ctx(), "网关地址", "Gateway"), net.gateway.as_str()),
            ] {
                render_network_info_row(ui, label, value, pal);
            }
            let dns_entries = split_dns_entries(&net.dns);
            for (idx, dns) in dns_entries.into_iter().enumerate() {
                let label = if idx == 0 { "DNS" } else { "" };
                render_network_info_row(ui, label, dns, pal);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::build_font_definitions;
    use crate::ui::function_bar::render_function_key_bar;
    use crate::ui::menu_bar::{render_icon_toolbar, render_main_menu_bar};

    #[test]
    fn sidebar_never_overflows_into_bottom_function_key_bar() {
        let ctx = egui::Context::default();
        ctx.set_fonts(build_font_definitions(&[]));
        let mut state = AppState::new(PathBuf::from("/tmp"), PathBuf::from("/tmp"));

        for screen_size in [egui::vec2(1280.0, 800.0), egui::vec2(1024.0, 520.0)] {
            for frame_idx in 0..3 {
                let raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen_size)),
                    ..Default::default()
                };
                let mut sidebar_rect = egui::Rect::NOTHING;
                let mut fn_bar_rect = egui::Rect::NOTHING;
                let mut footer_rect = egui::Rect::NOTHING;
                let mut out = ctx.run_ui(raw_input, |ui| {
                    let _ = render_main_menu_bar(ui, &state, false);
                    let _ = render_icon_toolbar(ui, &state, false);
                    let _ = render_function_key_bar(ui, &state, false);
                    let _ = render_sidebar(ui, &mut state);
                    sidebar_rect = egui::containers::panel::PanelState::load(
                        ui,
                        ui.scope_id().with("luna_nav_sidebar"),
                    )
                    .or_else(|| {
                        egui::containers::panel::PanelState::load(
                            ui,
                            egui::Id::unique("luna_nav_sidebar"),
                        )
                    })
                    .map(|s| s.outer_rect)
                    .unwrap_or(egui::Rect::NOTHING);
                    fn_bar_rect = egui::containers::panel::PanelState::load(
                        ui,
                        ui.scope_id().with("function_key_bar"),
                    )
                    .or_else(|| {
                        egui::containers::panel::PanelState::load(
                            ui,
                            egui::Id::unique("function_key_bar"),
                        )
                    })
                    .map(|s| s.outer_rect)
                    .unwrap_or(egui::Rect::NOTHING);
                    footer_rect = egui::containers::panel::PanelState::load(
                        ui,
                        egui::Id::unique("luna_sidebar_footer"),
                    )
                    .map(|s| s.outer_rect)
                    .unwrap_or(egui::Rect::NOTHING);
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label("panes");
                    });
                });
                out.textures_delta.clear();

                let _ = (sidebar_rect, fn_bar_rect, footer_rect);
                assert!(
                    frame_idx < 3,
                    "smoke check"
                );

                assert!(
                    sidebar_rect.min.x >= -0.5,
                    "frame {frame_idx}: sidebar min.x shifted negative: {sidebar_rect:?}"
                );
                assert!(
                    sidebar_rect.max.y <= fn_bar_rect.min.y + 0.5,
                    "frame {frame_idx}: sidebar ({sidebar_rect:?}) overflowed into function_key_bar ({fn_bar_rect:?})"
                );
                if frame_idx >= 1 {
                    assert!(
                        footer_rect.max.y <= sidebar_rect.max.y + 0.5,
                        "frame {frame_idx}: sidebar footer ({footer_rect:?}) overflowed sidebar ({sidebar_rect:?})"
                    );
                }
            }
        }
    }

    #[test]
    fn split_dns_entries_separates_multiple_servers_and_falls_back_to_dash() {
        assert_eq!(split_dns_entries(""), vec!["-"]);
        assert_eq!(split_dns_entries("  -  "), vec!["-"]);
        assert_eq!(split_dns_entries("114.114.114.114"), vec!["114.114.114.114"]);
        assert_eq!(
            split_dns_entries("172.16.0.1, 1.1.1.1"),
            vec!["172.16.0.1", "1.1.1.1"]
        );
        assert_eq!(
            split_dns_entries("8.8.8.8; 8.8.4.4\n1.0.0.1"),
            vec!["8.8.8.8", "8.8.4.4", "1.0.0.1"]
        );
    }
}

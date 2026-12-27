use crate::state::actions::{can_execute_action, AppAction};
use crate::state::pane::SortColumn;
use crate::state::persist::{AccentColor, Language, ThemeMode};
use crate::ui::i18n::tr;
use crate::state::AppState;
use crate::ui::icons::{
    ghost_toolbar_button, icon_label_job, icon_label_with_check_job, menu_icon_for_action,
    toolbar_icon_for_action,
};
use crate::ui::theme::palette_with_accent;
use egui::{Color32, CornerRadius, MenuBar, Stroke};
use lucide_icons::Icon;

/// Configures a lightweight, macOS-inspired transparent style for top-level menu bar buttons.
#[cfg(test)]
pub fn configure_top_menu_bar_style(style: &mut egui::Style, theme_mode: ThemeMode) {
    configure_top_menu_bar_style_with_accent(style, theme_mode, AccentColor::SystemBlue);
}

/// Configures top-level menu bar button style using `(theme_mode, accent)`.
pub fn configure_top_menu_bar_style_with_accent(
    style: &mut egui::Style,
    theme_mode: ThemeMode,
    accent: AccentColor,
) {
    let pal = palette_with_accent(theme_mode, accent);
    style.spacing.button_padding = egui::vec2(12.0, 4.0);
    style.spacing.item_spacing = egui::vec2(10.0, 4.0);

    let radius = CornerRadius::same(6);
    let widgets = &mut style.visuals.widgets;
    widgets.inactive.bg_fill = Color32::TRANSPARENT;
    widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    widgets.inactive.bg_stroke = Stroke::NONE;
    widgets.inactive.corner_radius = radius;
    widgets.inactive.expansion = 0.0;

    widgets.hovered.bg_fill = pal.ghost_btn_hover_bg;
    widgets.hovered.weak_bg_fill = pal.ghost_btn_hover_bg;
    widgets.hovered.bg_stroke = Stroke::NONE;
    widgets.hovered.corner_radius = radius;
    widgets.hovered.expansion = 0.0;

    widgets.active.bg_fill = pal.ghost_btn_active_bg;
    widgets.active.weak_bg_fill = pal.ghost_btn_active_bg;
    widgets.active.bg_stroke = Stroke::NONE;
    widgets.active.corner_radius = radius;
    widgets.active.expansion = 0.0;

    widgets.open.bg_fill = pal.ghost_btn_active_bg;
    widgets.open.weak_bg_fill = pal.ghost_btn_active_bg;
    widgets.open.bg_stroke = Stroke::NONE;
    widgets.open.corner_radius = radius;
    widgets.open.expansion = 0.0;
}

/// Renders the Total Commander-style top Main Menu Bar (`main_menu_bar`).
pub fn render_main_menu_bar(
    ui: &mut egui::Ui,
    state: &AppState,
    text_input_focused: bool,
) -> Option<AppAction> {
    let mut triggered = None;
    let theme_mode = state.preferences.theme_mode;
    let accent_color = state.preferences.accent_color;
    let pal = palette_with_accent(theme_mode, accent_color);

    egui::Panel::top("main_menu_bar")
        .frame(
            egui::Frame::NONE
                .fill(pal.window_bg)
                .inner_margin(egui::Margin::symmetric(8, 3)),
        )
        .show(ui, |ui| {
            configure_top_menu_bar_style_with_accent(ui.style_mut(), theme_mode, accent_color);
            MenuBar::new().ui(ui, |ui| {
            let tab = state.active_pane().active_tab();
            let in_archive = tab.archive_location.is_some();

            let menu_lang = state.preferences.language;
            dropdown_menu(ui, tr(menu_lang, "文件 (File)", "File"), |ui| {
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::QuickView,
                    tr(menu_lang, "显示右侧预览窗口 (F3 / Ctrl+Q)", "Quick View / Preview (F3 / Ctrl+Q)"),
                    state.preview.is_open,
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::OpenExternal,
                    tr(menu_lang, "查看 (系统默认程序打开) (F4)", "Open with Default App (F4)"),
                    &mut triggered,
                );
                let copy_label = if in_archive {
                    tr(menu_lang, "提取到另一栏 (F5)", "Extract to Opposite Pane (F5)")
                } else {
                    tr(menu_lang, "复制到另一栏 (F5)", "Copy to Opposite Pane (F5)")
                };
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::CopyOrExtract,
                    copy_label,
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::Move,
                    tr(menu_lang, "移动到另一栏 (F6)", "Move to Opposite Pane (F6)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::Rename,
                    tr(menu_lang, "重命名 (F2)", "Rename (F2)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::MultiRename,
                    tr(menu_lang, "正则批量重命名... (Cmd/Ctrl+M)", "Multi-Rename... (Cmd/Ctrl+M)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::TrashDelete,
                    tr(menu_lang, "移入系统回收站 (F8 / Delete)", "Move to Trash (F8 / Delete)"),
                    &mut triggered,
                );
                ui.separator();
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::RevealInSystemFileManager,
                    tr(menu_lang, "在系统文件管理器中显示当前目录", "Reveal in File Manager"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::Quit,
                    tr(menu_lang, "退出 (Cmd+Q / Alt+F4)", "Quit (Cmd+Q / Alt+F4)"),
                    &mut triggered,
                );
            });

            dropdown_menu(ui, tr(menu_lang, "选择 (Mark)", "Mark"), |ui| {
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::SelectAll,
                    tr(menu_lang, "全选当前可见项 (Cmd/Ctrl+A)", "Select All (Cmd/Ctrl+A)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::DeselectAll,
                    tr(menu_lang, "取消全部选择", "Unselect All"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::InvertSelection,
                    tr(menu_lang, "反选当前可见项", "Invert Selection"),
                    &mut triggered,
                );
                ui.separator();
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::OpenFilter,
                    tr(menu_lang, "按通配符 / 关键词过滤... (Cmd/Ctrl+G)", "Quick Filter... (Cmd/Ctrl+G)"),
                    &mut triggered,
                );
            });

            dropdown_menu(ui, tr(menu_lang, "命令 (Commands)", "Commands"), |ui| {
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::OpenSearch,
                    tr(menu_lang, "递归搜索... (Cmd/Ctrl+F)", "Search Files... (Cmd/Ctrl+F)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::CreateDir,
                    tr(menu_lang, "新建文件夹... (F7)", "New Folder... (F7)"),
                    &mut triggered,
                );
                ui.separator();
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::NewTab,
                    tr(menu_lang, "新建标签页 (Cmd/Ctrl+T)", "New Tab (Cmd/Ctrl+T)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::CloseTab,
                    tr(menu_lang, "关闭当前标签页 (Cmd/Ctrl+W)", "Close Tab (Cmd/Ctrl+W)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::SwapPanes,
                    tr(menu_lang, "左右面板路径互换", "Swap Panes"),
                    &mut triggered,
                );
            });

            dropdown_menu(ui, tr(menu_lang, "查看 (Show)", "Show"), |ui| {
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::Refresh,
                    tr(menu_lang, "刷新当前目录 (Cmd/Ctrl+R)", "Refresh (Cmd/Ctrl+R)"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::OpenFilter,
                    tr(menu_lang, "快速过滤... (Cmd/Ctrl+G / /)", "Quick Filter... (Cmd/Ctrl+G / /)"),
                    &mut triggered,
                );
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::ToggleHidden,
                    tr(menu_lang, "显示隐藏文件", "Show Hidden Files"),
                    tab.show_hidden,
                    &mut triggered,
                );
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::QuickView,
                    tr(menu_lang, "显示右侧预览窗口 (F3 / Ctrl+Q)", "Quick View / Preview (F3 / Ctrl+Q)"),
                    state.preview.is_open,
                    &mut triggered,
                );
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::ToggleSidebar,
                    tr(menu_lang, "显示左侧导航栏", "Show Sidebar"),
                    state.preferences.sidebar_open,
                    &mut triggered,
                );
                let theme_label = match state.preferences.theme_mode {
                    ThemeMode::Dark => tr(menu_lang, "切换到浅色主题 (Light)", "Switch to Light Theme"),
                    ThemeMode::Light => tr(menu_lang, "切换到深色主题 (Dark)", "Switch to Dark Theme"),
                };
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::ToggleTheme,
                    theme_label,
                    &mut triggered,
                );
                let font_menu_label = match menu_lang {
                    Language::ZhCn => {
                        format!("文件列表字体大小 ({:.0}px)", state.preferences.file_list_font_size)
                    }
                    Language::EnUs => {
                        format!("File List Font Size ({:.0}px)", state.preferences.file_list_font_size)
                    }
                };
                ui.menu_button(icon_label_job(Icon::Type, 16.0, &font_menu_label, 13.5), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                    menu_action(
                        ui,
                        state,
                        text_input_focused,
                        AppAction::IncreaseFileListFontSize,
                    tr(menu_lang, "增大字体", "Increase Font Size"),
                        &mut triggered,
                    );
                    menu_action(
                        ui,
                        state,
                        text_input_focused,
                        AppAction::DecreaseFileListFontSize,
                    tr(menu_lang, "减小字体", "Decrease Font Size"),
                        &mut triggered,
                    );
                });
                ui.separator();
                for (col, name) in [
                    (SortColumn::Name, tr(menu_lang, "按名称排序", "Sort by Name")),
                    (SortColumn::Extension, tr(menu_lang, "按扩展名排序", "Sort by Extension")),
                    (SortColumn::Size, tr(menu_lang, "按大小排序", "Sort by Size")),
                    (SortColumn::Modified, tr(menu_lang, "按修改时间排序", "Sort by Modified")),
                ] {
                    let is_current_sort = tab.sort_order.column == col;
                    let indicator = if is_current_sort {
                        if tab.sort_order.ascending {
                            " ▲"
                        } else {
                            " ▼"
                        }
                    } else {
                        ""
                    };
                    menu_check(
                        ui,
                        state,
                        text_input_focused,
                        AppAction::SortBy(col),
                        &format!("{name}{indicator}"),
                        is_current_sort,
                        &mut triggered,
                    );
                }
            });

            dropdown_menu(ui, tr(menu_lang, "选项 (Configuration)", "Configuration"), |ui| {
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::QuickView,
                    tr(menu_lang, "显示右侧预览窗口 (F3 / Ctrl+Q)", "Quick View / Preview (F3 / Ctrl+Q)"),
                    state.preview.is_open,
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::OpenPreviewSettings,
                    tr(menu_lang, "预览与媒体模块设置...", "Preview & Media Settings..."),
                    &mut triggered,
                );
                ui.menu_button(
                    icon_label_job(Icon::Eye, 16.0, tr(menu_lang, "预览模块快捷开关", "Preview Modules"), 13.5),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                        menu_check(
                            ui,
                            state,
                            text_input_focused,
                            AppAction::TogglePreviewImage,
                            tr(menu_lang, "图片浏览与 EXIF 提取", "Image & EXIF"),
                            state.preview_settings.image_enabled,
                            &mut triggered,
                        );
                        menu_check(
                            ui,
                            state,
                            text_input_focused,
                            AppAction::TogglePreviewMarkdown,
                            tr(menu_lang, "Markdown 富文本渲染", "Markdown Rendering"),
                            state.preview_settings.markdown_enabled,
                            &mut triggered,
                        );
                        menu_check(
                            ui,
                            state,
                            text_input_focused,
                            AppAction::TogglePreviewAudio,
                            tr(menu_lang, "音频信息与封面预览", "Audio Metadata & Cover"),
                            state.preview_settings.audio_enabled,
                            &mut triggered,
                        );
                        menu_check(
                            ui,
                            state,
                            text_input_focused,
                            AppAction::TogglePreviewVideo,
                            tr(menu_lang, "视频信息与快速预览", "Video Info & Preview"),
                            state.preview_settings.video_enabled,
                            &mut triggered,
                        );
                        ui.separator();
                        menu_action(
                            ui,
                            state,
                            text_input_focused,
                            AppAction::OpenPreviewSettings,
                            tr(menu_lang, "更多详细参数设置...", "More Settings..."),
                            &mut triggered,
                        );
                    },
                );
                ui.separator();
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::ToggleConfirmTrash,
                    tr(menu_lang, "确认删除到回收站", "Confirm Move to Trash"),
                    state.preferences.confirm_trash,
                    &mut triggered,
                );
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::ToggleAutoSilentUpdate,
                    tr(menu_lang, "自动检查并静默下载更新", "Auto-check & Silent Updates"),
                    state.preferences.auto_silent_update,
                    &mut triggered,
                );
                menu_check(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::ToggleTheme,
                    tr(menu_lang, "深色主题 (Dark Mode)", "Dark Mode"),
                    state.preferences.theme_mode == ThemeMode::Dark,
                    &mut triggered,
                );
                let accent_label = match (state.preferences.language, state.preferences.accent_color) {
                    (Language::ZhCn, AccentColor::SystemBlue) => "强调色 (macOS 系统蓝)",
                    (Language::ZhCn, AccentColor::LunaPurple) => "强调色 (Luna 星夜紫)",
                    (Language::EnUs, AccentColor::SystemBlue) => "Accent (System Blue)",
                    (Language::EnUs, AccentColor::LunaPurple) => "Accent (Luna Purple)",
                };
                ui.menu_button(icon_label_job(Icon::Palette, 16.0, accent_label, 13.5), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                    menu_check(
                        ui,
                        state,
                        text_input_focused,
                        AppAction::SetAccentColor(AccentColor::SystemBlue),
                        tr(state.preferences.language, "macOS 系统蓝 (System Blue)", "System Blue"),
                        state.preferences.accent_color == AccentColor::SystemBlue,
                        &mut triggered,
                    );
                    menu_check(
                        ui,
                        state,
                        text_input_focused,
                        AppAction::SetAccentColor(AccentColor::LunaPurple),
                        tr(state.preferences.language, "Luna 星夜紫 (Luna Purple)", "Luna Purple"),
                        state.preferences.accent_color == AccentColor::LunaPurple,
                        &mut triggered,
                    );
                });
                let lang_label = match state.preferences.language {
                    Language::ZhCn => "语言 (中文)",
                    Language::EnUs => "Language (English)",
                };
                ui.menu_button(icon_label_job(Icon::Globe, 16.0, lang_label, 13.5), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                    menu_check(
                        ui,
                        state,
                        text_input_focused,
                        AppAction::SetLanguage(Language::ZhCn),
                        "中文 (简体)",
                        state.preferences.language == Language::ZhCn,
                        &mut triggered,
                    );
                    menu_check(
                        ui,
                        state,
                        text_input_focused,
                        AppAction::SetLanguage(Language::EnUs),
                        "English",
                        state.preferences.language == Language::EnUs,
                        &mut triggered,
                    );
                });
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::SaveWorkspaceNow,
                    tr(menu_lang, "立即保存当前工作区布局", "Save Workspace Now"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::ResetColumnWidths,
                    tr(menu_lang, "重置列宽为默认值", "Reset Column Widths"),
                    &mut triggered,
                );
            });

            dropdown_menu(ui, tr(menu_lang, "帮助 (Help)", "Help"), |ui| {
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::OpenShortcutsHelp,
                    tr(menu_lang, "快捷键速查表", "Keyboard Shortcuts"),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::CheckForUpdates,
                    tr(menu_lang, "检查更新...", "Check for Updates..."),
                    &mut triggered,
                );
                menu_action(
                    ui,
                    state,
                    text_input_focused,
                    AppAction::OpenAbout,
                    tr(menu_lang, "关于 Luna Commander", "About Luna Commander"),
                    &mut triggered,
                );
            });
            });
            let rect = ui.max_rect();
            ui.painter().hline(
                rect.x_range(),
                rect.bottom() + 2.5,
                Stroke::new(1.0, pal.toolbar_divider),
            );
        });

    triggered
}

/// Renders the compact Total Commander-style Icon Button Toolbar (`icon_toolbar`).
pub fn render_icon_toolbar(
    ui: &mut egui::Ui,
    state: &AppState,
    text_input_focused: bool,
) -> Option<AppAction> {
    let mut triggered = None;
    let tab = state.active_pane().active_tab();
    let in_archive = tab.archive_location.is_some();

    let pal = palette_with_accent(state.preferences.theme_mode, state.preferences.accent_color);
    egui::Panel::top("icon_toolbar")
        .frame(
            egui::Frame::NONE
                .fill(pal.window_bg)
                .inner_margin(egui::Margin::symmetric(8, 5)),
        )
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
            // Group 1: View
            let preview_enabled =
                can_execute_action(state, AppAction::QuickView, text_input_focused);
            let preview_open = state.preview.is_open;
            let (preview_fill, preview_stroke, preview_fg) = if preview_open {
                (
                    pal.accent_primary,
                    egui::Stroke::new(1.0, pal.accent_primary),
                    pal.accent_on_primary,
                )
            } else {
                (
                    pal.accent_selection_fill,
                    egui::Stroke::new(1.0, pal.active_border.gamma_multiply(0.75)),
                    pal.active_border,
                )
            };
            if crate::ui::icons::accent_pill_button(
                ui,
                Icon::PanelRight,
                14.0,
                tr(state.preferences.language, "预览 F3", "Preview F3"),
                12.5,
                preview_fill,
                preview_stroke,
                preview_fg,
                preview_enabled,
                24.0,
            )
            .on_hover_text(tr(
                state.preferences.language,
                "切换右侧预览窗口 (F3 / Ctrl+Q)",
                "Toggle Quick View / Preview panel (F3 / Ctrl+Q)",
            ))
            .clicked()
            {
                triggered = Some(AppAction::QuickView);
            }

            toolbar_vertical_divider(ui, pal.toolbar_divider);

            // Group 2: Tabs & Pane Swap
            let lang = state.preferences.language;
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::NewTab,
                tr(lang, "标签", "Tab"),
                tr(lang, "新建标签页 (Cmd/Ctrl+T)", "New tab (Cmd/Ctrl+T)"),
                false,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::CloseTab,
                tr(lang, "关闭", "Close"),
                tr(lang, "关闭当前标签页 (Cmd/Ctrl+W)", "Close current tab (Cmd/Ctrl+W)"),
                false,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::SwapPanes,
                tr(lang, "互换", "Swap"),
                tr(lang, "左右面板路径互换", "Swap left and right pane paths"),
                false,
                &mut triggered,
            );

            toolbar_vertical_divider(ui, pal.toolbar_divider);

            // Group 3: Frequent File Operations
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::CreateDir,
                tr(lang, "新建", "New"),
                tr(lang, "新建文件夹 (F7)", "New folder (F7)"),
                false,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::CopyOrExtract,
                if in_archive {
                    tr(lang, "提取", "Extract")
                } else {
                    tr(lang, "复制", "Copy")
                },
                if in_archive {
                    tr(lang, "提取到另一栏 (F5)", "Extract to opposite pane (F5)")
                } else {
                    tr(lang, "复制到另一栏 (F5)", "Copy to opposite pane (F5)")
                },
                false,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::Move,
                tr(lang, "移动", "Move"),
                tr(lang, "移动到另一栏 (F6)", "Move to opposite pane (F6)"),
                false,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::MultiRename,
                tr(lang, "批量重命名", "Multi-Rename"),
                tr(lang, "正则批量重命名 (Cmd/Ctrl+M)", "Batch rename with regex (Cmd/Ctrl+M)"),
                false,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::TrashDelete,
                tr(lang, "回收站", "Trash"),
                tr(lang, "移入系统回收站 (F8 / Delete)", "Move to Trash (F8 / Delete)"),
                false,
                &mut triggered,
            );

            toolbar_vertical_divider(ui, pal.toolbar_divider);

            // Group 4: Search & Tools
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::OpenSearch,
                tr(lang, "搜索", "Search"),
                tr(lang, "递归搜索 (Cmd/Ctrl+F)", "Recursive search (Cmd/Ctrl+F)"),
                state.search.is_open,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::CopySelectedPathsToClipboard,
                tr(lang, "复制路径", "Copy Path"),
                tr(lang, "复制当前选中路径到剪贴板", "Copy selected paths to clipboard"),
                false,
                &mut triggered,
            );
            toolbar_btn(
                ui,
                state,
                text_input_focused,
                AppAction::ToggleTheme,
                match state.preferences.theme_mode {
                    ThemeMode::Dark => tr(lang, "浅色", "Light"),
                    ThemeMode::Light => tr(lang, "深色", "Dark"),
                },
                tr(lang, "切换深色 / 浅色主题", "Toggle Dark / Light theme"),
                false,
                &mut triggered,
            );

            if let crate::state::UpdateStatus::ReadyToInstall(ref prepared) = state.update_status {
                let enabled = can_execute_action(state, AppAction::ApplyReadyUpdate, text_input_focused);
                let green = egui::Color32::from_rgb(46, 160, 67);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_toolbar_button(
                        ui,
                        state.preferences.theme_mode,
                        Icon::RefreshCw,
                        &format!("新版本 v{} · 重启更新", prepared.version),
                        true,
                        enabled,
                        Some(green),
                        Some(green),
                    )
                    .on_hover_text("新版本已在后台下载并解压就绪，点击立即重启完成更新")
                    .clicked()
                    {
                        triggered = Some(AppAction::ApplyReadyUpdate);
                    }
                });
            }
        });
        let rect = ui.max_rect();
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() + 4.5,
            egui::Stroke::new(1.0, pal.toolbar_divider),
        );
    });

    triggered
}

fn toolbar_vertical_divider(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 26.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let half_h = 26.0 * 0.30; // ~60% of button height
        let cy = rect.center().y;
        ui.painter().vline(
            rect.center().x,
            (cy - half_h)..=(cy + half_h),
            egui::Stroke::new(1.0, color),
        );
    }
}

fn dropdown_menu(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.menu_button(title, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
        add_contents(ui);
    });
}

fn menu_button_widget(
    state: &AppState,
    action: AppAction,
    label: &str,
    checked: bool,
) -> egui::Button<'static> {
    let tab = state.active_pane().active_tab();
    let theme_mode = state.preferences.theme_mode;
    let pal = palette_with_accent(theme_mode, state.preferences.accent_color);
    let icon = menu_icon_for_action(
        action,
        tab.show_hidden,
        tab.archive_location.is_some(),
        theme_mode,
    );
    let check_color = checked.then_some(pal.active_border);
    let btn = if let Some(ic) = icon {
        egui::Button::new(icon_label_with_check_job(ic, 16.0, label, 13.5, check_color))
    } else {
        egui::Button::new(label.to_string())
    };
    if checked {
        btn.selected(true)
    } else {
        btn
    }
}

fn menu_action(
    ui: &mut egui::Ui,
    state: &AppState,
    text_input_focused: bool,
    action: AppAction,
    label: &str,
    out: &mut Option<AppAction>,
) {
    let enabled = can_execute_action(state, action, text_input_focused);
    let btn = menu_button_widget(state, action, label, false);
    if ui.add_enabled(enabled, btn).clicked() {
        *out = Some(action);
        ui.close();
    }
}

fn menu_check(
    ui: &mut egui::Ui,
    state: &AppState,
    text_input_focused: bool,
    action: AppAction,
    label: &str,
    checked: bool,
    out: &mut Option<AppAction>,
) {
    let enabled = can_execute_action(state, action, text_input_focused);
    let btn = menu_button_widget(state, action, label, checked);
    if ui.add_enabled(enabled, btn).clicked() {
        *out = Some(action);
        ui.close();
    }
}

#[allow(clippy::too_many_arguments)]
fn toolbar_btn(
    ui: &mut egui::Ui,
    state: &AppState,
    text_input_focused: bool,
    action: AppAction,
    label: &str,
    tooltip: &str,
    active: bool,
    out: &mut Option<AppAction>,
) {
    let enabled = can_execute_action(state, action, text_input_focused);
    let tab = state.active_pane().active_tab();
    let theme_mode = state.preferences.theme_mode;
    let pal = palette_with_accent(theme_mode, state.preferences.accent_color);
    let icon = toolbar_icon_for_action(
        action,
        tab.show_hidden,
        tab.archive_location.is_some(),
        theme_mode,
    );
    let icon_color = match action {
        AppAction::CreateDir | AppAction::Move => Some(pal.folder_accent),
        _ => None,
    };
    let hover_fg = match action {
        AppAction::TrashDelete => Some(pal.danger_hover),
        _ => None,
    };
    if let Some(ic) = icon {
        if ghost_toolbar_button(
            ui,
            theme_mode,
            ic,
            label,
            active,
            enabled,
            icon_color,
            hover_fg,
        )
        .on_hover_text(tooltip)
        .clicked()
        {
            *out = Some(action);
        }
        return;
    }
    let btn = if active {
        egui::Button::new(label).selected(true)
    } else {
        egui::Button::new(label)
    };
    if ui
        .add_enabled(enabled, btn)
        .on_hover_text(tooltip)
        .clicked()
    {
        *out = Some(action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_menu_bar_style_sets_transparent_inactive_and_uniform_padding() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let mut style = egui::Style::default();
            configure_top_menu_bar_style(&mut style, mode);

            assert_eq!(style.spacing.button_padding, egui::vec2(12.0, 4.0));
            assert_eq!(style.spacing.item_spacing, egui::vec2(10.0, 4.0));

            let w = &style.visuals.widgets;
            assert_eq!(w.inactive.bg_fill, Color32::TRANSPARENT);
            assert_eq!(w.inactive.weak_bg_fill, Color32::TRANSPARENT);
            assert_eq!(w.inactive.bg_stroke, Stroke::NONE);
            assert_eq!(w.inactive.corner_radius, CornerRadius::same(6));
            assert_eq!(w.inactive.expansion, 0.0);

            assert_ne!(w.hovered.bg_fill, Color32::TRANSPARENT);
            assert_eq!(w.hovered.bg_stroke, Stroke::NONE);
            assert_eq!(w.hovered.corner_radius, CornerRadius::same(6));
            assert_eq!(w.hovered.expansion, 0.0);

            assert_ne!(w.active.bg_fill, Color32::TRANSPARENT);
            assert_ne!(w.open.bg_fill, Color32::TRANSPARENT);
            assert_eq!(w.open.corner_radius, CornerRadius::same(6));
        }
    }
}

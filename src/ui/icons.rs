use crate::io::archive::is_supported_archive;
use crate::io::DirEntryInfo;
use crate::state::actions::AppAction;
use crate::state::pane::SortColumn;
use crate::state::persist::ThemeMode;
use crate::ui::fonts::LUCIDE_FONT_KEY;
use crate::ui::theme::{current_accent_color, palette_with_accent};
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, RichText};
use lucide_icons::Icon;

pub const SQUARE_ICON_BUTTON_SIZE: f32 = 26.0;
pub const COMPACT_ICON_BUTTON_SIZE: f32 = 24.0;

fn build_ghost_job(
    icon: Icon,
    icon_size: f32,
    icon_color: Color32,
    label: &str,
    text_size: f32,
    text_color: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        &icon.unicode().to_string(),
        0.0,
        TextFormat {
            font_id: FontId::new(icon_size, lucide_family()),
            color: icon_color,
            valign: egui::Align::Center,
            ..Default::default()
        },
    );
    if !label.is_empty() {
        job.append(
            label,
            5.0,
            TextFormat {
                font_id: FontId::new(text_size, FontFamily::Proportional),
                color: text_color,
                valign: egui::Align::Center,
                ..Default::default()
            },
        );
    }
    job
}

#[allow(clippy::too_many_arguments)]
fn ghost_button_impl(
    ui: &mut egui::Ui,
    theme_mode: ThemeMode,
    icon: Icon,
    icon_size: f32,
    label: &str,
    min_size: egui::Vec2,
    padding: egui::Vec2,
    active: bool,
    enabled: bool,
    icon_color: Option<Color32>,
    hover_fg: Option<Color32>,
) -> egui::Response {
    let text_size = 13.5;
    let measure_job = build_ghost_job(
        icon,
        icon_size,
        Color32::WHITE,
        label,
        text_size,
        Color32::WHITE,
    );
    let measure_galley = ui.painter().layout_job(measure_job);
    let desired = (measure_galley.size() + padding * 2.0).max(min_size);

    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired, sense);

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let pal = palette_with_accent(theme_mode, current_accent_color(ui.ctx()));
        let (fill, stroke, text_fg, icon_fg) = if !enabled {
            (
                pal.ghost_btn_inactive_bg,
                egui::Stroke::NONE,
                pal.ghost_btn_disabled_fg,
                pal.ghost_btn_disabled_fg,
            )
        } else if active {
            let fill = if response.is_pointer_button_down_on() {
                pal.ghost_btn_active_bg
            } else {
                pal.ghost_btn_toggled_bg
            };
            (
                fill,
                egui::Stroke::new(1.0, pal.ghost_btn_toggled_stroke),
                pal.active_border,
                pal.active_border,
            )
        } else if response.is_pointer_button_down_on() {
            let fg = hover_fg.unwrap_or(pal.text_primary);
            let ic_fg = hover_fg.or(icon_color).unwrap_or(fg);
            (
                pal.ghost_btn_active_bg,
                egui::Stroke::new(1.0, pal.ghost_btn_hover_stroke),
                fg,
                ic_fg,
            )
        } else if response.hovered() {
            let fg = hover_fg.unwrap_or(pal.text_primary);
            let ic_fg = hover_fg.or(icon_color).unwrap_or(fg);
            (
                pal.ghost_btn_hover_bg,
                egui::Stroke::new(1.0, pal.ghost_btn_hover_stroke),
                fg,
                ic_fg,
            )
        } else {
            (
                pal.ghost_btn_inactive_bg,
                egui::Stroke::NONE,
                pal.text_primary,
                icon_color.unwrap_or(pal.text_primary),
            )
        };

        if fill != Color32::TRANSPARENT || stroke != egui::Stroke::NONE {
            ui.painter().rect(
                rect,
                egui::CornerRadius::same(6),
                fill,
                stroke,
                egui::StrokeKind::Inside,
            );
        }

        let job = build_ghost_job(icon, icon_size, icon_fg, label, text_size, text_fg);
        let galley = ui.painter().layout_job(job);
        let pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(pos, galley, text_fg);
    }

    response
}

/// Renders a modern ghost toolbar button with optional label and semantic colors.
#[allow(clippy::too_many_arguments)]
pub fn ghost_toolbar_button(
    ui: &mut egui::Ui,
    theme_mode: ThemeMode,
    icon: Icon,
    label: &str,
    active: bool,
    enabled: bool,
    icon_color: Option<Color32>,
    hover_fg: Option<Color32>,
) -> egui::Response {
    let min_size = if label.is_empty() {
        egui::vec2(SQUARE_ICON_BUTTON_SIZE, SQUARE_ICON_BUTTON_SIZE)
    } else {
        egui::vec2(0.0, SQUARE_ICON_BUTTON_SIZE)
    };
    let padding = if label.is_empty() {
        egui::vec2(4.0, 4.0)
    } else {
        egui::vec2(8.0, 4.0)
    };
    ghost_button_impl(
        ui,
        theme_mode,
        icon,
        16.0,
        label,
        min_size,
        padding,
        active,
        enabled,
        icon_color,
        hover_fg,
    )
}

/// Renders a compact square ghost icon button (e.g., `24x24` for breadcrumbs & tabs).
pub fn ghost_icon_button(
    ui: &mut egui::Ui,
    theme_mode: ThemeMode,
    icon: Icon,
    size: f32,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    ghost_button_impl(
        ui,
        theme_mode,
        icon,
        15.0,
        "",
        egui::vec2(size, size),
        egui::vec2(3.0, 3.0),
        selected,
        enabled,
        None,
        None,
    )
}

/// Renders a uniform square ghost icon-only button (`26x26`) with centered 16px Lucide icon.
pub fn add_square_icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    let theme_mode = if ui.visuals().dark_mode {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    ghost_toolbar_button(ui, theme_mode, icon, "", selected, enabled, None, None)
}

/// Returns the dedicated `FontFamily` for Lucide vector icons.
pub fn lucide_family() -> FontFamily {
    FontFamily::Name(LUCIDE_FONT_KEY.into())
}

/// Builds a `RichText` rendering a Lucide icon at `size` inheriting the widget's foreground color.
pub fn icon_rich_text(icon: Icon, size: f32) -> RichText {
    RichText::new(icon.unicode().to_string())
        .family(lucide_family())
        .size(size)
}

/// Builds a `RichText` rendering a Lucide icon with an explicit `color`.
pub fn icon_colored(icon: Icon, size: f32, color: Color32) -> RichText {
    icon_rich_text(icon, size).color(color)
}

/// Builds a `LayoutJob` combining a Lucide icon and a text label, both inheriting
/// the button's active/hover/disabled text color via `Color32::PLACEHOLDER`.
pub fn icon_label_job(icon: Icon, icon_size: f32, label: &str, text_size: f32) -> LayoutJob {
    icon_colored_label_job(icon, icon_size, Color32::PLACEHOLDER, label, text_size)
}

/// Builds a `LayoutJob` combining a colored Lucide icon and a text label (inheriting
/// the widget's text color via `Color32::PLACEHOLDER`), both vertically centered.
pub fn icon_colored_label_job(
    icon: Icon,
    icon_size: f32,
    icon_color: Color32,
    label: &str,
    text_size: f32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        &icon.unicode().to_string(),
        0.0,
        TextFormat {
            font_id: FontId::new(icon_size, lucide_family()),
            color: icon_color,
            valign: egui::Align::Center,
            ..Default::default()
        },
    );
    if !label.is_empty() {
        job.append(
            &format!(" {label}"),
            0.0,
            TextFormat {
                font_id: FontId::new(text_size, FontFamily::Proportional),
                color: Color32::PLACEHOLDER,
                valign: egui::Align::Center,
                ..Default::default()
            },
        );
    }
    job
}

/// Builds a `LayoutJob` like `icon_label_job`, optionally appending a right-side
/// Lucide checkmark icon (`Icon::Check`) when `checked_color` is `Some`.
pub fn icon_label_with_check_job(
    icon: Icon,
    icon_size: f32,
    label: &str,
    text_size: f32,
    checked_color: Option<Color32>,
) -> LayoutJob {
    let mut job = icon_label_job(icon, icon_size, label, text_size);
    if let Some(col) = checked_color {
        job.append(
            &Icon::Check.unicode().to_string(),
            10.0,
            TextFormat {
                font_id: FontId::new(15.0, lucide_family()),
                color: col,
                valign: egui::Align::Center,
                ..Default::default()
            },
        );
    }
    job
}

/// Maps a directory entry to a semantic Lucide icon using in-memory metadata/extension only.
pub fn entry_icon(entry: &DirEntryInfo) -> Icon {
    if entry.name == ".." {
        return Icon::CornerLeftUp;
    }
    if entry.is_dir {
        return Icon::Folder;
    }
    if is_supported_archive(&entry.path) {
        return Icon::FileArchive;
    }

    let ext = entry
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h" | "hpp" | "go"
        | "java" | "kt" | "swift" | "json" | "toml" | "yaml" | "yml" | "xml" | "html"
        | "css" | "scss" | "sh" | "zsh" | "sql" => Icon::FileCode,
        "txt" | "md" | "log" | "csv" | "ini" | "conf" | "env" | "pdf" | "doc" | "docx" => {
            Icon::FileText
        }
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "icns" | "tiff" => {
            Icon::FileImage
        }
        _ => Icon::File,
    }
}

/// Maps toolbar actions to their corresponding Lucide icon.
pub fn toolbar_icon_for_action(
    action: AppAction,
    show_hidden: bool,
    in_archive: bool,
    theme_mode: ThemeMode,
) -> Option<Icon> {
    Some(match action {
        AppAction::Refresh => Icon::RefreshCw,
        AppAction::GoParent => Icon::CornerLeftUp,
        AppAction::ToggleHidden => {
            if show_hidden {
                Icon::Eye
            } else {
                Icon::EyeOff
            }
        }
        AppAction::QuickView => Icon::PanelRight,
        AppAction::NewTab => Icon::Plus,
        AppAction::CloseTab => Icon::X,
        AppAction::SwapPanes => Icon::ArrowLeftRight,
        AppAction::CreateDir => Icon::FolderPlus,
        AppAction::CopyOrExtract => {
            if in_archive {
                Icon::FolderUp
            } else {
                Icon::Copy
            }
        }
        AppAction::Move => Icon::FolderInput,
        AppAction::MultiRename => Icon::FilePenLine,
        AppAction::TrashDelete => Icon::Trash2,
        AppAction::OpenSearch => Icon::Search,
        AppAction::CopySelectedPathsToClipboard => Icon::ClipboardCopy,
        AppAction::ToggleTheme => match theme_mode {
            ThemeMode::Dark => Icon::Sun,
            ThemeMode::Light => Icon::Moon,
        },
        AppAction::ToggleSidebar => Icon::PanelLeft,
        _ => return None,
    })
}

/// Maps main menu actions to their corresponding Lucide icon.
pub fn menu_icon_for_action(
    action: AppAction,
    show_hidden: bool,
    in_archive: bool,
    theme_mode: ThemeMode,
) -> Option<Icon> {
    if let Some(icon) = toolbar_icon_for_action(action, show_hidden, in_archive, theme_mode) {
        return Some(icon);
    }
    Some(match action {
        AppAction::OpenExternal => Icon::ExternalLink,
        AppAction::Rename => Icon::Pencil,
        AppAction::RevealInSystemFileManager => Icon::FolderOpen,
        AppAction::Quit => Icon::LogOut,
        AppAction::SelectAll => Icon::SquareCheck,
        AppAction::DeselectAll => Icon::Square,
        AppAction::InvertSelection => Icon::ArrowUpDown,
        AppAction::OpenFilter => Icon::ListFilter,
        AppAction::SortBy(SortColumn::Name) => Icon::ArrowDownAz,
        AppAction::SortBy(SortColumn::Size) => Icon::HardDrive,
        AppAction::SortBy(SortColumn::Modified) => Icon::Clock,
        AppAction::ToggleConfirmTrash => Icon::ShieldCheck,
        AppAction::SaveWorkspaceNow => Icon::Save,
        AppAction::ResetColumnWidths => Icon::RotateCcw,
        AppAction::OpenShortcutsHelp => Icon::Keyboard,
        AppAction::CheckForUpdates => Icon::Download,
        AppAction::OpenAbout => Icon::Info,
        AppAction::IncreaseFileListFontSize => Icon::ZoomIn,
        AppAction::DecreaseFileListFontSize => Icon::ZoomOut,
        AppAction::SetAccentColor(_) => Icon::Palette,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::build_font_definitions;
    use std::path::PathBuf;

    fn make_entry(name: &str, is_dir: bool) -> DirEntryInfo {
        DirEntryInfo {
            name: name.to_string(),
            path: PathBuf::from(format!("/tmp/{name}")),
            is_dir,
            is_symlink: false,
            is_hidden: false,
            size: if is_dir { None } else { Some(10) },
            modified: None,
            metadata_error: None,
        }
    }

    #[test]
    fn font_definitions_registers_lucide_without_affecting_cjk_or_latin() {
        let defs = build_font_definitions(&[]);
        assert!(defs.font_data.contains_key(LUCIDE_FONT_KEY));
        assert_eq!(
            defs.families
                .get(&lucide_family())
                .map(|v| v.as_slice()),
            Some(&[LUCIDE_FONT_KEY.to_string()][..])
        );
        assert!(!defs.families[&FontFamily::Proportional].is_empty());
        assert!(!defs.families[&FontFamily::Monospace].is_empty());
    }

    #[test]
    fn entry_icon_maps_parent_dir_archive_code_text_image_and_file() {
        assert_eq!(
            entry_icon(&make_entry("..", true)).unicode(),
            Icon::CornerLeftUp.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("docs", true)).unicode(),
            Icon::Folder.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("app.zip", false)).unicode(),
            Icon::FileArchive.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("src.tar.gz", false)).unicode(),
            Icon::FileArchive.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("main.rs", false)).unicode(),
            Icon::FileCode.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("notes.md", false)).unicode(),
            Icon::FileText.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("photo.png", false)).unicode(),
            Icon::FileImage.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("data.bin", false)).unicode(),
            Icon::File.unicode()
        );
    }

    #[test]
    fn toolbar_icon_for_action_covers_all_toolbar_actions() {
        let toolbar_actions = [
            AppAction::Refresh,
            AppAction::GoParent,
            AppAction::ToggleHidden,
            AppAction::QuickView,
            AppAction::NewTab,
            AppAction::CloseTab,
            AppAction::SwapPanes,
            AppAction::CreateDir,
            AppAction::CopyOrExtract,
            AppAction::Move,
            AppAction::MultiRename,
            AppAction::TrashDelete,
            AppAction::OpenSearch,
            AppAction::CopySelectedPathsToClipboard,
            AppAction::ToggleTheme,
            AppAction::ToggleSidebar,
        ];
        for act in toolbar_actions {
            assert!(
                toolbar_icon_for_action(act, false, false, ThemeMode::Dark).is_some(),
                "missing toolbar icon for {act:?}"
            );
        }
    }

    #[test]
    fn menu_icon_for_action_covers_all_menu_actions() {
        let menu_actions = [
            AppAction::QuickView,
            AppAction::OpenExternal,
            AppAction::CopyOrExtract,
            AppAction::Move,
            AppAction::Rename,
            AppAction::MultiRename,
            AppAction::TrashDelete,
            AppAction::RevealInSystemFileManager,
            AppAction::Quit,
            AppAction::SelectAll,
            AppAction::DeselectAll,
            AppAction::InvertSelection,
            AppAction::OpenFilter,
            AppAction::OpenSearch,
            AppAction::CreateDir,
            AppAction::NewTab,
            AppAction::CloseTab,
            AppAction::SwapPanes,
            AppAction::Refresh,
            AppAction::ToggleHidden,
            AppAction::ToggleSidebar,
            AppAction::ToggleTheme,
            AppAction::SortBy(SortColumn::Name),
            AppAction::SortBy(SortColumn::Size),
            AppAction::SortBy(SortColumn::Modified),
            AppAction::ToggleConfirmTrash,
            AppAction::SaveWorkspaceNow,
            AppAction::ResetColumnWidths,
            AppAction::OpenShortcutsHelp,
            AppAction::CheckForUpdates,
            AppAction::OpenAbout,
            AppAction::IncreaseFileListFontSize,
            AppAction::DecreaseFileListFontSize,
            AppAction::SetAccentColor(crate::state::persist::AccentColor::LunaPurple),
        ];
        for act in menu_actions {
            assert!(
                menu_icon_for_action(act, false, false, ThemeMode::Dark).is_some(),
                "missing menu icon for {act:?}"
            );
        }
    }
}

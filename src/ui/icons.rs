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
    let icon_font = FontId::new(icon_size, lucide_family());
    let text_font = FontId::new(text_size, FontFamily::Proportional);
    let gap = if label.is_empty() { 0.0 } else { 5.0 };

    let measure_icon = ui.painter().layout_no_wrap(
        icon.unicode().to_string(),
        icon_font.clone(),
        Color32::WHITE,
    );
    let measure_text = if label.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(
            label.to_string(),
            text_font.clone(),
            Color32::WHITE,
        ))
    };
    let content_w = measure_icon.size().x
        + gap
        + measure_text.as_ref().map_or(0.0, |g| g.size().x);
    let content_h = measure_icon
        .size()
        .y
        .max(measure_text.as_ref().map_or(0.0, |g| g.size().y));
    let desired = (egui::vec2(content_w, content_h) + padding * 2.0).max(min_size);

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

        let icon_galley = ui
            .painter()
            .layout_no_wrap(icon.unicode().to_string(), icon_font, icon_fg);
        let text_galley = if label.is_empty() {
            None
        } else {
            Some(
                ui.painter()
                    .layout_no_wrap(label.to_string(), text_font.clone(), text_fg),
            )
        };
        let total_w = icon_galley.size().x
            + gap
            + text_galley.as_ref().map_or(0.0, |g| g.size().x);
        let start_x = rect.center().x - total_w * 0.5;
        let icon_center_y = if icon_galley.mesh_bounds.is_positive() {
            icon_galley.mesh_bounds.center().y
        } else {
            icon_galley.size().y * 0.5
        };
        let icon_pos = egui::pos2(start_x, rect.center().y - icon_center_y);
        let icon_w = icon_galley.size().x;
        ui.painter().galley(icon_pos, icon_galley, icon_fg);

        if let Some(tg) = text_galley {
            let text_center_y = text_optical_center_y(ui, text_font, label);
            let text_pos = egui::pos2(start_x + icon_w + gap, rect.center().y - text_center_y);
            ui.painter().galley(text_pos, tg, text_fg);
        }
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

/// Returns a stable optical vertical center offset (`y` relative to galley origin) for a label
/// rendered with `font`.
///
/// Using the bounding box of a fixed reference glyph (`"H"` for Latin-only labels, `"中"` when
/// CJK characters are present) ensures that:
/// - Words with descenders (`Copy`, `Preview`) and words without (`Tab`, `Close`, `Move`) share
///   one exact baseline and align their cap-height center with Lucide icons.
/// - Pure CJK labels remain optically centered on their em-box.
pub fn text_optical_center_y(ui: &egui::Ui, font: FontId, text: &str) -> f32 {
    let ref_str = if text.chars().any(|c| c as u32 >= 0x2E80) {
        "中"
    } else {
        "H"
    };
    let ref_galley = ui
        .painter()
        .layout_no_wrap(ref_str.to_string(), font, Color32::TRANSPARENT);
    if ref_galley.mesh_bounds.is_positive() {
        ref_galley.mesh_bounds.center().y
    } else {
        ref_galley.size().y * 0.5
    }
}

/// Paints already-laid-out icon and label galleys optically centered by glyph bounds.
#[allow(clippy::too_many_arguments)]
fn paint_centered_galleys(
    ui: &egui::Ui,
    rect: egui::Rect,
    icon_galley: std::sync::Arc<egui::Galley>,
    icon_color: Color32,
    text_galley: Option<std::sync::Arc<egui::Galley>>,
    text_color: Color32,
    gap: f32,
    left_pad: Option<f32>,
) {
    let icon_w = icon_galley.size().x;
    let total_w = icon_w + text_galley.as_ref().map_or(0.0, |g| gap + g.size().x);
    let start_x = match left_pad {
        Some(pad) => rect.left() + pad,
        None => rect.center().x - total_w * 0.5,
    };
    let icon_cy = if icon_galley.mesh_bounds.is_positive() {
        icon_galley.mesh_bounds.center().y
    } else {
        icon_galley.size().y * 0.5
    };
    ui.painter().galley(
        egui::pos2(start_x, rect.center().y - icon_cy),
        icon_galley,
        icon_color,
    );
    if let Some(tg) = text_galley {
        let text_cy = tg
            .job
            .sections
            .first()
            .map(|s| text_optical_center_y(ui, s.format.font_id.clone(), &tg.job.text))
            .unwrap_or_else(|| {
                if tg.mesh_bounds.is_positive() {
                    tg.mesh_bounds.center().y
                } else {
                    tg.size().y * 0.5
                }
            });
        ui.painter().galley(
            egui::pos2(start_x + icon_w + gap, rect.center().y - text_cy),
            tg,
            text_color,
        );
    }
}

/// Renders an emphasized pill button with optically centered Lucide icon and label.
#[allow(clippy::too_many_arguments)]
pub fn accent_pill_button(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_size: f32,
    label: &str,
    text_size: f32,
    fill: Color32,
    stroke: egui::Stroke,
    fg: Color32,
    enabled: bool,
    height: f32,
) -> egui::Response {
    let gap = 5.0;
    let pad_x = 10.0;
    let icon_galley = ui.painter().layout_no_wrap(
        icon.unicode().to_string(),
        FontId::new(icon_size, lucide_family()),
        fg,
    );
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::new(text_size, FontFamily::Proportional),
        fg,
    );
    let desired = egui::vec2(
        (pad_x * 2.0 + icon_galley.size().x + gap + text_galley.size().x).ceil(),
        height,
    );
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired, sense);
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if ui.is_rect_visible(rect) {
        let (eff_fill, eff_stroke, eff_fg) = if !enabled {
            (
                fill.gamma_multiply(0.5),
                stroke.color.gamma_multiply(0.5),
                fg.gamma_multiply(0.45),
            )
        } else if response.is_pointer_button_down_on() || response.hovered() {
            (fill.gamma_multiply(1.15), stroke.color, fg)
        } else {
            (fill, stroke.color, fg)
        };
        ui.painter().rect(
            rect,
            egui::CornerRadius::same(5),
            eff_fill,
            egui::Stroke::new(stroke.width, eff_stroke),
            egui::StrokeKind::Inside,
        );
        paint_centered_galleys(
            ui,
            rect,
            icon_galley,
            eff_fg,
            Some(text_galley),
            eff_fg,
            gap,
            None,
        );
    }
    response
}

/// Renders a compact collapsible sidebar section header with a muted semibold look
/// (Finder-style: smaller than row items, stronger visual weight via subtle subpixel thickening,
/// and muted secondary color).
#[allow(clippy::too_many_arguments)]
pub fn centered_icon_section_header(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_size: f32,
    color: Color32,
    label: &str,
    text_size: f32,
    height: f32,
) -> egui::Response {
    let gap = 5.0;
    let pad_x = 5.0;
    let icon_galley = ui.painter().layout_no_wrap(
        icon.unicode().to_string(),
        FontId::new(icon_size, lucide_family()),
        color,
    );
    let text_font = FontId::new(text_size, FontFamily::Proportional);
    let text_galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), text_font.clone(), color);
    let width = (pad_x * 2.0 + icon_galley.size().x + gap + text_galley.size().x).ceil();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(4),
                ui.visuals().widgets.hovered.weak_bg_fill,
            );
        }
        let icon_w = icon_galley.size().x;
        let icon_cy = if icon_galley.mesh_bounds.is_positive() {
            icon_galley.mesh_bounds.center().y
        } else {
            icon_galley.size().y * 0.5
        };
        let text_cy = text_optical_center_y(ui, text_font, label);
        ui.painter().galley(
            egui::pos2(rect.left() + pad_x, rect.center().y - icon_cy),
            icon_galley,
            color,
        );
        let text_pos = egui::pos2(rect.left() + pad_x + icon_w + gap, rect.center().y - text_cy);
        ui.painter()
            .galley(text_pos, text_galley.clone(), color);
        // Subtle horizontal pass gives crisp semibold weight when no separate bold font is loaded.
        ui.painter().galley(
            text_pos + egui::vec2(0.45, 0.0),
            text_galley,
            color.gamma_multiply(0.55),
        );
    }
    response
}

/// Renders a left-aligned sidebar navigation/action item with optically centered icon and label.
#[allow(clippy::too_many_arguments)]
pub fn centered_icon_nav_item(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_size: f32,
    icon_color: Color32,
    label: &str,
    text_size: f32,
    selected: bool,
    enabled: bool,
    height: f32,
    fill_width: bool,
) -> egui::Response {
    let gap = 6.0;
    let pad_x = 5.0;
    let icon_galley = ui.painter().layout_no_wrap(
        icon.unicode().to_string(),
        FontId::new(icon_size, lucide_family()),
        icon_color,
    );
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::new(text_size, FontFamily::Proportional),
        ui.visuals().text_color(),
    );
    let width = if fill_width {
        ui.available_width().max(40.0)
    } else {
        (pad_x * 2.0 + icon_galley.size().x + gap + text_galley.size().x).ceil()
    };
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let bg = if selected {
            visuals.selection.bg_fill
        } else if enabled && response.hovered() {
            visuals.widgets.hovered.weak_bg_fill
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(4), bg);
        }
        let text_fg = if !enabled {
            visuals.weak_text_color()
        } else if selected {
            visuals.selection.stroke.color
        } else {
            visuals.text_color()
        };
        let eff_icon_fg = if !enabled {
            icon_color.gamma_multiply(0.45)
        } else if icon_color == Color32::PLACEHOLDER {
            text_fg
        } else {
            icon_color
        };
        paint_centered_galleys(
            ui,
            rect,
            icon_galley,
            eff_icon_fg,
            Some(text_galley),
            text_fg,
            gap,
            Some(pad_x),
        );
    }
    response
}

/// Renders an archive preview row with optically centered icon, name, and right-aligned size text.
#[allow(clippy::too_many_arguments)]
pub fn paint_centered_icon_label_preview(
    ui: &egui::Ui,
    rect: egui::Rect,
    icon: Icon,
    icon_size: f32,
    icon_color: Color32,
    name: &str,
    text_size: f32,
    text_color: Color32,
    right_text: &str,
) {
    let icon_galley = ui.painter().layout_no_wrap(
        icon.unicode().to_string(),
        FontId::new(icon_size, lucide_family()),
        icon_color,
    );
    let size_galley = ui.painter().layout_no_wrap(
        right_text.to_string(),
        FontId::monospace((text_size - 1.5).max(10.0)),
        ui.visuals().weak_text_color(),
    );
    let size_w = size_galley.size().x;
    let max_name_w = (rect.width() - 6.0 - icon_galley.size().x - 6.0 - size_w - 12.0).max(20.0);
    let mut name_job = LayoutJob::single_section(
        name.to_string(),
        TextFormat {
            font_id: FontId::new(text_size, FontFamily::Proportional),
            color: text_color,
            ..Default::default()
        },
    );
    name_job.wrap = egui::text::TextWrapping::truncate_at_width(max_name_w);
    let name_galley = ui.painter().layout_job(name_job);

    let icon_cy = if icon_galley.mesh_bounds.is_positive() {
        icon_galley.mesh_bounds.center().y
    } else {
        icon_galley.size().y * 0.5
    };
    let name_cy =
        text_optical_center_y(ui, FontId::new(text_size, FontFamily::Proportional), name);
    let size_cy = text_optical_center_y(
        ui,
        FontId::monospace((text_size - 1.5).max(10.0)),
        right_text,
    );
    let icon_w = icon_galley.size().x;
    ui.painter().galley(
        egui::pos2(rect.left() + 6.0, rect.center().y - icon_cy),
        icon_galley,
        icon_color,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 6.0 + icon_w + 6.0, rect.center().y - name_cy),
        name_galley,
        text_color,
    );
    ui.painter().galley(
        egui::pos2(rect.right() - 6.0 - size_w, rect.center().y - size_cy),
        size_galley,
        ui.visuals().weak_text_color(),
    );
}

/// Renders a non-interactive icon + label heading with optically centered glyph alignment.
#[allow(clippy::too_many_arguments)]
pub fn centered_icon_heading(
    ui: &mut egui::Ui,
    icon: Icon,
    icon_size: f32,
    icon_color: Color32,
    label: &str,
    text_size: f32,
    text_color: Color32,
    height: f32,
) -> egui::Response {
    let gap = 5.0;
    let icon_galley = ui.painter().layout_no_wrap(
        icon.unicode().to_string(),
        FontId::new(icon_size, lucide_family()),
        icon_color,
    );
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::new(text_size, FontFamily::Proportional),
        text_color,
    );
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2((icon_galley.size().x + gap + text_galley.size().x).ceil(), height),
        egui::Sense::hover(),
    );
    if ui.is_rect_visible(rect) {
        paint_centered_galleys(
            ui,
            rect,
            icon_galley,
            icon_color,
            Some(text_galley),
            text_color,
            gap,
            Some(0.0),
        );
    }
    response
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
        // MS Office & compatible document suites
        "doc" | "docx" | "docm" | "dot" | "dotx" | "dotm" | "rtf" | "odt" | "pages" => {
            Icon::FileText
        }
        "xls" | "xlsx" | "xlsm" | "xlsb" | "xlt" | "xltx" | "xltm" | "csv" | "tsv" | "ods"
        | "numbers" => Icon::FileSpreadsheet,
        "ppt" | "pptx" | "pptm" | "pot" | "potx" | "potm" | "pps" | "ppsx" | "odp" | "key" => {
            Icon::Presentation
        }
        "mdb" | "accdb" | "db" | "sqlite" | "sqlite3" => Icon::Database,
        "msg" | "eml" | "pst" | "ost" => Icon::Mail,
        "one" | "onetoc2" => Icon::BookOpen,
        "pdf" => Icon::FileText,

        // Archives (beyond previewable set)
        "rar" | "bz2" | "xz" | "zst" | "dmg" | "iso" => Icon::FileArchive,

        // Source code & web
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h" | "hpp" | "go" | "java"
        | "kt" | "swift" | "json" | "xml" | "html" | "css" | "scss" | "sql" | "vue" | "svelte"
        | "php" | "rb" => Icon::FileCode,

        // Shell scripts
        "sh" | "zsh" | "bash" | "bat" | "cmd" | "ps1" => Icon::Terminal,

        // Config & plain text
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "env" => Icon::Settings,
        "txt" | "md" | "markdown" | "log" => Icon::FileText,

        // Images, audio, video
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "icns" | "tiff"
        | "tif" | "heic" | "heif" | "avif" => Icon::FileImage,
        "mp3" | "flac" | "wav" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "aiff" | "aif"
        | "wma" | "wv" | "mpc" | "ape" | "spx" => Icon::Music,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "flv" | "wmv" | "mpg" | "mpeg"
        | "mts" | "m2ts" | "3gp" | "ogv" => Icon::Film,

        // Apps / installers & fonts
        "exe" | "msi" | "app" | "pkg" | "deb" | "rpm" | "appimage" => Icon::AppWindow,
        "ttf" | "otf" | "woff" | "woff2" | "ttc" => Icon::Type,

        _ => Icon::File,
    }
}

/// Returns a distinct brand/semantic color for file icons (notably MS Office Word/Excel/PowerPoint,
/// Access, Outlook, OneNote, and PDF). Falls back to `default_color` for other entries.
pub fn entry_icon_color(
    entry: &DirEntryInfo,
    theme_mode: ThemeMode,
    default_color: Color32,
) -> Color32 {
    if entry.name == ".." || entry.is_dir || entry.metadata_error.is_some() {
        return default_color;
    }
    let ext = entry
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_dark = theme_mode == ThemeMode::Dark;
    match ext.as_str() {
        // Word — official blue
        "doc" | "docx" | "docm" | "dot" | "dotx" | "dotm" | "rtf" | "odt" | "pages" => {
            if is_dark {
                Color32::from_rgb(91, 155, 213)
            } else {
                Color32::from_rgb(43, 87, 154)
            }
        }
        // Excel — official green
        "xls" | "xlsx" | "xlsm" | "xlsb" | "xlt" | "xltx" | "xltm" | "csv" | "tsv" | "ods"
        | "numbers" => {
            if is_dark {
                Color32::from_rgb(77, 184, 122)
            } else {
                Color32::from_rgb(33, 115, 70)
            }
        }
        // PowerPoint — official orange
        "ppt" | "pptx" | "pptm" | "pot" | "potx" | "potm" | "pps" | "ppsx" | "odp" | "key" => {
            if is_dark {
                Color32::from_rgb(240, 124, 86)
            } else {
                Color32::from_rgb(210, 71, 38)
            }
        }
        // Access / database — burgundy
        "mdb" | "accdb" | "db" | "sqlite" | "sqlite3" => {
            if is_dark {
                Color32::from_rgb(220, 107, 110)
            } else {
                Color32::from_rgb(164, 55, 58)
            }
        }
        // Outlook / mail — sky blue
        "msg" | "eml" | "pst" | "ost" => {
            if is_dark {
                Color32::from_rgb(89, 177, 246)
            } else {
                Color32::from_rgb(0, 120, 212)
            }
        }
        // OneNote — purple
        "one" | "onetoc2" => {
            if is_dark {
                Color32::from_rgb(180, 122, 217)
            } else {
                Color32::from_rgb(119, 25, 170)
            }
        }
        // PDF — red
        "pdf" => {
            if is_dark {
                Color32::from_rgb(242, 107, 116)
            } else {
                Color32::from_rgb(200, 35, 51)
            }
        }
        _ => default_color,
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
        AppAction::HistoryBack => Icon::ArrowLeft,
        AppAction::HistoryForward => Icon::ArrowRight,
        AppAction::OpenHotlist => Icon::Bookmark,
        AppAction::OpenTerminal => Icon::Terminal,
        AppAction::OpenProperties => Icon::Info,
        AppAction::CalculateDirSizes => Icon::HardDrive,
        AppAction::CreateArchive => Icon::FileArchive,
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
        AppAction::CreateFile => Icon::FilePlus,
        AppAction::PermanentDelete => Icon::Trash2,
        AppAction::ClipboardCopyFiles => Icon::Copy,
        AppAction::ClipboardCutFiles => Icon::Scissors,
        AppAction::ClipboardPasteFiles => Icon::ClipboardPaste,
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
        AppAction::SortBy(SortColumn::Extension) => Icon::Tag,
        AppAction::SortBy(SortColumn::Size) => Icon::HardDrive,
        AppAction::SortBy(SortColumn::Modified) => Icon::Clock,
        AppAction::ToggleConfirmTrash => Icon::ShieldCheck,
        AppAction::ToggleAutoSilentUpdate => Icon::Download,
        AppAction::OpenPreviewSettings => Icon::SlidersHorizontal,
        AppAction::TogglePreviewImage => Icon::FileImage,
        AppAction::TogglePreviewMarkdown => Icon::FileText,
        AppAction::TogglePreviewAudio => Icon::Music,
        AppAction::TogglePreviewVideo => Icon::Film,
        AppAction::SaveWorkspaceNow => Icon::Save,
        AppAction::ResetColumnWidths => Icon::RotateCcw,
        AppAction::OpenShortcutsHelp => Icon::Keyboard,
        AppAction::CheckForUpdates => Icon::Download,
        AppAction::ApplyReadyUpdate => Icon::RefreshCw,
        AppAction::OpenAbout => Icon::Info,
        AppAction::IncreaseFileListFontSize => Icon::ZoomIn,
        AppAction::DecreaseFileListFontSize => Icon::ZoomOut,
        AppAction::SetAccentColor(_) => Icon::Palette,
        AppAction::SetLanguage(_) => Icon::Globe,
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
        // MS Office icons & brand colors
        assert_eq!(
            entry_icon(&make_entry("report.docx", false)).unicode(),
            Icon::FileText.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("budget.xlsx", false)).unicode(),
            Icon::FileSpreadsheet.unicode()
        );
        assert_eq!(
            entry_icon(&make_entry("slides.pptx", false)).unicode(),
            Icon::Presentation.unicode()
        );
        let word_c = entry_icon_color(
            &make_entry("report.docx", false),
            ThemeMode::Light,
            Color32::BLACK,
        );
        let excel_c = entry_icon_color(
            &make_entry("budget.xlsx", false),
            ThemeMode::Light,
            Color32::BLACK,
        );
        let ppt_c = entry_icon_color(
            &make_entry("slides.pptx", false),
            ThemeMode::Light,
            Color32::BLACK,
        );
        assert!(word_c.b() > word_c.r());
        assert!(excel_c.g() > excel_c.r() && excel_c.g() > excel_c.b());
        assert!(ppt_c.r() > ppt_c.g() && ppt_c.g() > ppt_c.b());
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
            AppAction::SortBy(SortColumn::Extension),
            AppAction::SortBy(SortColumn::Size),
            AppAction::SortBy(SortColumn::Modified),
            AppAction::ToggleConfirmTrash,
            AppAction::ToggleAutoSilentUpdate,
            AppAction::OpenPreviewSettings,
            AppAction::TogglePreviewImage,
            AppAction::TogglePreviewMarkdown,
            AppAction::TogglePreviewAudio,
            AppAction::TogglePreviewVideo,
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

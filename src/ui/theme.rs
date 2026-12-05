use crate::state::persist::{AccentColor, ThemeMode};
use egui::{Color32, Visuals};

pub const DEFAULT_TABLE_ROW_HEIGHT: f32 = 26.0;

/// Visual classification of a row in the file table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowVisualState {
    Normal,
    CursorOnly,
    SelectedOnly,
    CursorAndSelected,
}

/// Maps `(is_cursor, is_selected)` to one of the four distinct row visual states.
pub fn classify_row_state(is_cursor: bool, is_selected: bool) -> RowVisualState {
    match (is_cursor, is_selected) {
        (true, true) => RowVisualState::CursorAndSelected,
        (true, false) => RowVisualState::CursorOnly,
        (false, true) => RowVisualState::SelectedOnly,
        (false, false) => RowVisualState::Normal,
    }
}

/// Clamps table row height to a readable range for CJK/Latin typography.
pub fn clamp_row_height(height: f32) -> f32 {
    height.clamp(20.0, 48.0)
}

/// Structured color palette for Dark and Light themes.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub window_bg: Color32,
    pub pane_bg: Color32,
    pub inactive_pane_bg: Color32,
    pub zebra_bg: Color32,
    pub active_border: Color32,
    pub inactive_border: Color32,
    pub text_primary: Color32,
    #[allow(dead_code)]
    pub text_secondary: Color32,
    pub dir_color: Color32,
    pub archive_color: Color32,
    pub file_color: Color32,
    pub error_color: Color32,
    pub cursor_bg: Color32,
    #[allow(dead_code)]
    pub selected_bg: Color32,
    pub selected_text: Color32,
    #[allow(dead_code)]
    pub cursor_and_selected_bg: Color32,
    pub ghost_btn_inactive_bg: Color32,
    pub ghost_btn_hover_bg: Color32,
    pub ghost_btn_active_bg: Color32,
    pub ghost_btn_hover_stroke: Color32,
    pub ghost_btn_toggled_bg: Color32,
    pub ghost_btn_toggled_stroke: Color32,
    pub ghost_btn_disabled_fg: Color32,
    pub toolbar_divider: Color32,
    pub folder_accent: Color32,
    pub danger_hover: Color32,
    pub accent_primary: Color32,
    pub accent_on_primary: Color32,
    #[allow(dead_code)]
    pub accent_selection_fill: Color32,
    #[allow(dead_code)]
    pub accent_border: Color32,
    pub accent_cursor_stroke: Color32,
    pub inactive_selection_fill: Color32,
}

/// Returns the structured palette for `mode` with the default `SystemBlue` accent.
#[cfg(test)]
pub fn palette(mode: ThemeMode) -> ThemePalette {
    palette_with_accent(mode, AccentColor::SystemBlue)
}

/// Returns the structured palette dynamically derived for `(mode, accent)`.
pub fn palette_with_accent(mode: ThemeMode, accent: AccentColor) -> ThemePalette {
    let (accent_primary, accent_border, accent_cursor_stroke) = match (mode, accent) {
        (ThemeMode::Dark, AccentColor::SystemBlue) => (
            Color32::from_rgb(10, 132, 255),
            Color32::from_rgb(64, 156, 255),
            Color32::from_rgb(90, 170, 255),
        ),
        (ThemeMode::Light, AccentColor::SystemBlue) => (
            Color32::from_rgb(0, 122, 255),
            Color32::from_rgb(38, 138, 255),
            Color32::from_rgb(0, 122, 255),
        ),
        (ThemeMode::Dark, AccentColor::LunaPurple) => (
            Color32::from_rgb(157, 123, 255),
            Color32::from_rgb(167, 139, 250),
            Color32::from_rgb(180, 156, 255),
        ),
        (ThemeMode::Light, AccentColor::LunaPurple) => (
            Color32::from_rgb(110, 68, 255),
            Color32::from_rgb(124, 86, 255),
            Color32::from_rgb(110, 68, 255),
        ),
    };
    let [ar, ag, ab, _] = accent_primary.to_array();
    let [br, bg, bb, _] = accent_border.to_array();
    let accent_selection_fill = match mode {
        ThemeMode::Dark => Color32::from_rgba_unmultiplied(ar, ag, ab, 42),
        ThemeMode::Light => Color32::from_rgba_unmultiplied(ar, ag, ab, 36),
    };
    let accent_toggled_stroke = Color32::from_rgba_unmultiplied(br, bg, bb, 110);

    match mode {
        ThemeMode::Dark => ThemePalette {
            window_bg: Color32::from_rgb(24, 26, 31),
            pane_bg: Color32::from_rgb(30, 33, 40),
            inactive_pane_bg: Color32::from_rgb(25, 27, 33),
            zebra_bg: Color32::from_rgb(35, 39, 47),
            active_border: accent_border,
            inactive_border: Color32::from_rgb(56, 60, 70),
            text_primary: Color32::from_rgb(228, 232, 240),
            text_secondary: Color32::from_rgb(156, 163, 175),
            dir_color: Color32::from_rgb(138, 188, 248),
            archive_color: Color32::from_rgb(196, 152, 235),
            file_color: Color32::from_rgb(220, 224, 232),
            error_color: Color32::from_rgb(235, 110, 110),
            cursor_bg: match accent {
                AccentColor::SystemBlue => Color32::from_rgb(38, 72, 114),
                AccentColor::LunaPurple => Color32::from_rgb(66, 54, 108),
            },
            selected_bg: Color32::from_rgb(78, 62, 28),
            selected_text: Color32::from_rgb(252, 211, 102),
            cursor_and_selected_bg: Color32::from_rgb(88, 86, 42),
            ghost_btn_inactive_bg: Color32::TRANSPARENT,
            ghost_btn_hover_bg: Color32::from_white_alpha(20),
            ghost_btn_active_bg: Color32::from_white_alpha(34),
            ghost_btn_hover_stroke: Color32::from_white_alpha(26),
            ghost_btn_toggled_bg: accent_selection_fill,
            ghost_btn_toggled_stroke: accent_toggled_stroke,
            ghost_btn_disabled_fg: Color32::from_rgba_unmultiplied(228, 232, 240, 96),
            toolbar_divider: Color32::from_white_alpha(28),
            folder_accent: Color32::from_rgb(235, 180, 82),
            danger_hover: Color32::from_rgb(248, 113, 113),
            accent_primary,
            accent_on_primary: Color32::WHITE,
            accent_selection_fill,
            accent_border,
            accent_cursor_stroke,
            inactive_selection_fill: Color32::from_rgb(48, 52, 62),
        },
        ThemeMode::Light => ThemePalette {
            window_bg: Color32::from_rgb(241, 243, 247),
            pane_bg: Color32::from_rgb(255, 255, 255),
            inactive_pane_bg: Color32::from_rgb(246, 247, 250),
            zebra_bg: Color32::from_rgb(245, 247, 251),
            active_border: accent_border,
            inactive_border: Color32::from_rgb(208, 214, 224),
            text_primary: Color32::from_rgb(24, 28, 36),
            text_secondary: Color32::from_rgb(96, 106, 122),
            dir_color: Color32::from_rgb(29, 78, 216),
            archive_color: Color32::from_rgb(126, 34, 206),
            file_color: Color32::from_rgb(31, 41, 55),
            error_color: Color32::from_rgb(200, 40, 40),
            cursor_bg: match accent {
                AccentColor::SystemBlue => Color32::from_rgb(218, 234, 255),
                AccentColor::LunaPurple => Color32::from_rgb(233, 226, 255),
            },
            selected_bg: Color32::from_rgb(254, 240, 199),
            selected_text: Color32::from_rgb(146, 64, 14),
            cursor_and_selected_bg: Color32::from_rgb(232, 220, 168),
            ghost_btn_inactive_bg: Color32::TRANSPARENT,
            ghost_btn_hover_bg: Color32::from_black_alpha(14),
            ghost_btn_active_bg: Color32::from_black_alpha(24),
            ghost_btn_hover_stroke: Color32::from_black_alpha(20),
            ghost_btn_toggled_bg: accent_selection_fill,
            ghost_btn_toggled_stroke: accent_toggled_stroke,
            ghost_btn_disabled_fg: Color32::from_rgba_unmultiplied(24, 28, 36, 96),
            toolbar_divider: Color32::from_black_alpha(24),
            folder_accent: Color32::from_rgb(217, 119, 6),
            danger_hover: Color32::from_rgb(220, 38, 38),
            accent_primary,
            accent_on_primary: Color32::WHITE,
            accent_selection_fill,
            accent_border,
            accent_cursor_stroke,
            inactive_selection_fill: Color32::from_rgb(228, 231, 238),
        },
    }
}

/// Reads the currently active `AccentColor` stored in `egui::Context` (defaults to `SystemBlue`).
pub fn current_accent_color(ctx: &egui::Context) -> AccentColor {
    ctx.data(|d| d.get_temp::<AccentColor>(egui::Id::new("luna_accent_color")))
        .unwrap_or_default()
}

/// Applies the selected `(ThemeMode, AccentColor)` visuals and harmonious spacing to `egui::Context`.
pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode, accent: AccentColor) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("luna_accent_color"), accent));
    let p = palette_with_accent(mode, accent);
    let mut visuals = match mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };
    visuals.window_fill = p.window_bg;
    visuals.panel_fill = p.window_bg;
    visuals.faint_bg_color = p.zebra_bg;
    visuals.selection.bg_fill = p.cursor_bg;
    visuals.selection.stroke = egui::Stroke::new(1.5, p.accent_cursor_stroke);
    visuals.widgets.noninteractive.fg_stroke.color = p.text_primary;
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::persist::ColumnWidths;

    #[test]
    fn row_visual_state_and_palettes_distinguish_all_states() {
        assert_eq!(classify_row_state(false, false), RowVisualState::Normal);
        assert_eq!(classify_row_state(true, false), RowVisualState::CursorOnly);
        assert_eq!(
            classify_row_state(false, true),
            RowVisualState::SelectedOnly
        );
        assert_eq!(
            classify_row_state(true, true),
            RowVisualState::CursorAndSelected
        );

        let dark = palette(ThemeMode::Dark);
        let light = palette(ThemeMode::Light);
        assert_ne!(dark.window_bg, light.window_bg);
        assert_ne!(dark.cursor_bg, dark.selected_bg);
        assert_ne!(light.cursor_bg, light.selected_bg);
    }

    #[test]
    fn clamp_row_height_and_column_widths_prevent_invalid_values() {
        assert_eq!(clamp_row_height(-10.0), 20.0);
        assert_eq!(clamp_row_height(26.0), 26.0);
        assert_eq!(clamp_row_height(200.0), 48.0);

        let widths = ColumnWidths {
            name: -5.0,
            size: 1.0,
            modified: 9999.0,
        }
        .clamped();
        assert_eq!(widths.name, 120.0);
        assert_eq!(widths.size, 50.0);
        assert_eq!(widths.modified, 500.0);
    }

    #[test]
    fn ghost_button_palette_defines_all_states_with_valid_contrast() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let p = palette(mode);
            assert_eq!(p.ghost_btn_inactive_bg, Color32::TRANSPARENT);
            assert_ne!(p.ghost_btn_hover_bg, Color32::TRANSPARENT);
            assert!(p.ghost_btn_active_bg.a() > p.ghost_btn_hover_bg.a());
            assert_ne!(p.ghost_btn_toggled_bg, Color32::TRANSPARENT);
            assert!(p.ghost_btn_disabled_fg.a() < p.text_primary.a());
            assert!(p.ghost_btn_disabled_fg.a() >= 80 && p.ghost_btn_disabled_fg.a() <= 115);
            assert_ne!(p.toolbar_divider, Color32::TRANSPARENT);
        }
    }

    #[test]
    fn all_theme_mode_and_accent_combinations_produce_distinct_contrasty_tokens() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let blue = palette_with_accent(mode, AccentColor::SystemBlue);
            let purple = palette_with_accent(mode, AccentColor::LunaPurple);

            assert_ne!(blue.accent_primary, purple.accent_primary);
            assert_ne!(blue.accent_border, purple.accent_border);
            assert_ne!(blue.cursor_bg, purple.cursor_bg);

            for pal in [blue, purple] {
                assert_ne!(pal.accent_primary, Color32::TRANSPARENT);
                assert_ne!(pal.accent_selection_fill, Color32::TRANSPARENT);
                assert_ne!(pal.accent_border, Color32::TRANSPARENT);
                assert_ne!(pal.accent_on_primary, pal.accent_primary);
                assert_ne!(pal.inactive_selection_fill, pal.cursor_bg);
            }
        }
    }
}

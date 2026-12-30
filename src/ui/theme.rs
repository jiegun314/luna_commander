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
            window_bg: Color32::from_rgb(34, 35, 38),
            pane_bg: Color32::from_rgb(28, 28, 30),
            inactive_pane_bg: Color32::from_rgb(31, 31, 34),
            zebra_bg: Color32::from_rgb(35, 35, 38),
            active_border: accent_border,
            inactive_border: Color32::from_white_alpha(20),
            text_primary: Color32::from_rgb(235, 235, 240),
            text_secondary: Color32::from_rgb(152, 152, 159),
            dir_color: Color32::from_rgb(90, 178, 255),
            archive_color: Color32::from_rgb(196, 152, 235),
            file_color: Color32::from_rgb(229, 229, 234),
            error_color: Color32::from_rgb(255, 105, 97),
            cursor_bg: match accent {
                AccentColor::SystemBlue => Color32::from_rgb(34, 68, 108),
                AccentColor::LunaPurple => Color32::from_rgb(62, 50, 102),
            },
            selected_bg: Color32::from_rgb(78, 62, 28),
            selected_text: Color32::from_rgb(252, 211, 102),
            cursor_and_selected_bg: Color32::from_rgb(88, 86, 42),
            ghost_btn_inactive_bg: Color32::TRANSPARENT,
            ghost_btn_hover_bg: Color32::from_white_alpha(18),
            ghost_btn_active_bg: Color32::from_white_alpha(28),
            ghost_btn_hover_stroke: Color32::from_white_alpha(22),
            ghost_btn_toggled_bg: accent_selection_fill,
            ghost_btn_toggled_stroke: accent_toggled_stroke,
            ghost_btn_disabled_fg: Color32::from_rgba_unmultiplied(235, 235, 240, 96),
            toolbar_divider: Color32::from_white_alpha(18),
            folder_accent: Color32::from_rgb(235, 180, 82),
            danger_hover: Color32::from_rgb(255, 118, 112),
            accent_primary,
            accent_on_primary: Color32::WHITE,
            accent_selection_fill,
            accent_border,
            accent_cursor_stroke,
            inactive_selection_fill: Color32::from_rgb(56, 56, 60),
        },
        ThemeMode::Light => ThemePalette {
            window_bg: Color32::from_rgb(245, 245, 247),
            pane_bg: Color32::from_rgb(255, 255, 255),
            inactive_pane_bg: Color32::from_rgb(244, 245, 248),
            zebra_bg: Color32::from_rgb(241, 242, 246),
            active_border: accent_border,
            inactive_border: Color32::from_black_alpha(18),
            text_primary: Color32::from_rgb(29, 29, 31),
            text_secondary: Color32::from_rgb(110, 110, 115),
            dir_color: Color32::from_rgb(0, 102, 224),
            archive_color: Color32::from_rgb(126, 34, 206),
            file_color: Color32::from_rgb(34, 34, 38),
            error_color: Color32::from_rgb(229, 72, 77),
            cursor_bg: match accent {
                AccentColor::SystemBlue => Color32::from_rgb(218, 234, 255),
                AccentColor::LunaPurple => Color32::from_rgb(233, 226, 255),
            },
            selected_bg: Color32::from_rgb(254, 240, 199),
            selected_text: Color32::from_rgb(146, 64, 14),
            cursor_and_selected_bg: Color32::from_rgb(232, 220, 168),
            ghost_btn_inactive_bg: Color32::TRANSPARENT,
            ghost_btn_hover_bg: Color32::from_black_alpha(10),
            ghost_btn_active_bg: Color32::from_black_alpha(18),
            ghost_btn_hover_stroke: Color32::from_black_alpha(12),
            ghost_btn_toggled_bg: accent_selection_fill,
            ghost_btn_toggled_stroke: accent_toggled_stroke,
            ghost_btn_disabled_fg: Color32::from_rgb(152, 152, 159),
            toolbar_divider: Color32::from_black_alpha(14),
            folder_accent: Color32::from_rgb(217, 119, 6),
            danger_hover: Color32::from_rgb(229, 72, 77),
            accent_primary,
            accent_on_primary: Color32::WHITE,
            accent_selection_fill,
            accent_border,
            accent_cursor_stroke,
            inactive_selection_fill: Color32::from_rgb(232, 232, 237),
        },
    }
}

/// Reads the currently active `AccentColor` stored in `egui::Context` (defaults to `SystemBlue`).
pub fn current_accent_color(ctx: &egui::Context) -> AccentColor {
    ctx.data(|d| d.get_temp::<AccentColor>(egui::Id::unique("luna_accent_color")))
        .unwrap_or_default()
}

/// Visual tokens for macOS-native (`NSAlert` / Sheet) modal dialogs.
#[derive(Debug, Clone, Copy)]
pub struct ModalStyle {
    pub backdrop_scrim: Color32,
    pub card_bg: Color32,
    pub card_stroke: egui::Stroke,
    pub card_corner_radius: u8,
    pub card_padding: egui::Margin,
    pub card_shadow: egui::Shadow,
    pub button_corner_radius: u8,
    pub button_padding: egui::Vec2,
    pub button_min_width: f32,
    pub primary_fill: Color32,
    pub primary_fg: Color32,
    pub destructive_fill: Color32,
    pub destructive_fg: Color32,
    pub secondary_fill: Color32,
    pub secondary_hover_fill: Color32,
    pub secondary_stroke: egui::Stroke,
    pub secondary_fg: Color32,
    pub title_color: Color32,
    pub description_color: Color32,
    pub badge_accent_bg: Color32,
    pub badge_accent_fg: Color32,
    pub badge_destructive_bg: Color32,
    pub badge_destructive_fg: Color32,
    pub input_bg: Color32,
    pub input_focus_stroke: Color32,
}

/// Computes `ModalStyle` tokens for the active `(ThemeMode, AccentColor)`.
pub fn modal_style(mode: ThemeMode, accent: AccentColor) -> ModalStyle {
    let pal = palette_with_accent(mode, accent);
    let [ar, ag, ab, _] = pal.accent_primary.to_array();
    match mode {
        ThemeMode::Dark => ModalStyle {
            backdrop_scrim: Color32::from_black_alpha(115),
            card_bg: Color32::from_rgb(38, 38, 42),
            card_stroke: egui::Stroke::new(1.0, Color32::from_white_alpha(26)),
            card_corner_radius: 12,
            card_padding: egui::Margin {
                left: 22,
                right: 22,
                top: 20,
                bottom: 20,
            },
            card_shadow: egui::Shadow {
                offset: [0, 12],
                blur: 32,
                spread: 2,
                color: Color32::from_black_alpha(125),
            },
            button_corner_radius: 6,
            button_padding: egui::vec2(14.0, 5.0),
            button_min_width: 72.0,
            primary_fill: pal.accent_primary,
            primary_fg: pal.accent_on_primary,
            destructive_fill: Color32::from_rgb(255, 69, 58),
            destructive_fg: Color32::WHITE,
            secondary_fill: Color32::from_white_alpha(18),
            secondary_hover_fill: Color32::from_white_alpha(30),
            secondary_stroke: egui::Stroke::new(1.0, Color32::from_white_alpha(26)),
            secondary_fg: pal.text_primary,
            title_color: pal.text_primary,
            description_color: pal.text_secondary,
            badge_accent_bg: Color32::from_rgba_unmultiplied(ar, ag, ab, 36),
            badge_accent_fg: pal.accent_primary,
            badge_destructive_bg: Color32::from_rgba_unmultiplied(255, 69, 58, 36),
            badge_destructive_fg: Color32::from_rgb(255, 88, 78),
            input_bg: Color32::from_rgb(28, 30, 36),
            input_focus_stroke: pal.accent_primary,
        },
        ThemeMode::Light => ModalStyle {
            backdrop_scrim: Color32::from_black_alpha(86),
            card_bg: Color32::from_rgb(252, 253, 255),
            card_stroke: egui::Stroke::new(1.0, Color32::from_black_alpha(26)),
            card_corner_radius: 12,
            card_padding: egui::Margin {
                left: 22,
                right: 22,
                top: 20,
                bottom: 20,
            },
            card_shadow: egui::Shadow {
                offset: [0, 10],
                blur: 28,
                spread: 1,
                color: Color32::from_black_alpha(64),
            },
            button_corner_radius: 6,
            button_padding: egui::vec2(14.0, 5.0),
            button_min_width: 72.0,
            primary_fill: pal.accent_primary,
            primary_fg: pal.accent_on_primary,
            destructive_fill: Color32::from_rgb(255, 59, 48),
            destructive_fg: Color32::WHITE,
            secondary_fill: Color32::from_black_alpha(12),
            secondary_hover_fill: Color32::from_black_alpha(22),
            secondary_stroke: egui::Stroke::new(1.0, Color32::from_black_alpha(22)),
            secondary_fg: pal.text_primary,
            title_color: pal.text_primary,
            description_color: pal.text_secondary,
            badge_accent_bg: Color32::from_rgba_unmultiplied(ar, ag, ab, 28),
            badge_accent_fg: pal.accent_primary,
            badge_destructive_bg: Color32::from_rgba_unmultiplied(255, 59, 48, 28),
            badge_destructive_fg: Color32::from_rgb(225, 45, 38),
            input_bg: Color32::WHITE,
            input_focus_stroke: pal.accent_primary,
        },
    }
}

/// Applies the selected `(ThemeMode, AccentColor)` visuals and harmonious spacing to `egui::Context`.
pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode, accent: AccentColor) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("luna_accent_color"), accent));
    let p = palette_with_accent(mode, accent);
    let (egui_theme, mut visuals) = match mode {
        ThemeMode::Dark => (egui::Theme::Dark, Visuals::dark()),
        ThemeMode::Light => (egui::Theme::Light, Visuals::light()),
    };
    visuals.window_fill = p.window_bg;
    visuals.panel_fill = p.window_bg;
    visuals.faint_bg_color = p.zebra_bg;
    visuals.table.stripe_fill = Some(p.zebra_bg);
    visuals.selection.bg_fill = p.cursor_bg;
    visuals.selection.stroke = egui::Stroke::new(1.5, p.accent_cursor_stroke);
    visuals.widgets.noninteractive.fg_stroke.color = p.text_primary;
    // Pin egui's active theme so Windows OS dark/light preference never swaps visuals out from under us.
    ctx.set_theme(egui_theme);
    ctx.set_visuals_of(egui_theme, visuals.clone());
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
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
            assert_ne!(p.ghost_btn_disabled_fg, p.text_primary);
            match mode {
                ThemeMode::Dark => {
                    assert!(p.ghost_btn_disabled_fg.a() < p.text_primary.a());
                    assert!(
                        p.ghost_btn_disabled_fg.a() >= 80 && p.ghost_btn_disabled_fg.a() <= 115
                    );
                }
                ThemeMode::Light => {
                    // Solid muted neutral gray (#98989F) on light surface avoids muddy alpha wash.
                    assert_eq!(p.ghost_btn_disabled_fg.a(), 255);
                    assert!(p.ghost_btn_disabled_fg.r() > p.text_primary.r());
                }
            }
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

    #[test]
    fn macos_modal_style_tokens_are_valid_and_non_transparent() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for accent in [AccentColor::SystemBlue, AccentColor::LunaPurple] {
                let s = modal_style(mode, accent);
                assert_eq!(s.card_corner_radius, 12);
                assert_eq!(s.button_corner_radius, 6);
                assert_eq!(s.card_padding.left, 22);
                assert_eq!(s.card_padding.right, 22);
                assert_eq!(s.card_padding.top, 20);
                assert_eq!(s.card_padding.bottom, 20);
                assert!(s.button_min_width >= 72.0);
                assert_ne!(s.backdrop_scrim, Color32::TRANSPARENT);
                assert_ne!(s.card_bg, Color32::TRANSPARENT);
                assert_ne!(s.primary_fill, Color32::TRANSPARENT);
                assert_ne!(s.destructive_fill, Color32::TRANSPARENT);
                assert_ne!(s.secondary_fill, Color32::TRANSPARENT);
                assert_ne!(s.primary_fg, s.primary_fill);
                assert_ne!(s.destructive_fg, s.destructive_fill);
            }
        }
    }
}

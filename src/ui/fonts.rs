use egui::{FontData, FontDefinitions, FontFamily, FontId, FontTweak, TextStyle};
use std::sync::Arc;

const CJK_FONT_KEY: &str = "system_cjk";
const CJK_MONO_FONT_KEY: &str = "system_cjk_mono";
pub const LUCIDE_FONT_KEY: &str = "lucide";
pub const SARASA_UI_FONT_KEY: &str = "SarasaUiSC-Regular";
pub const SARASA_GOTHIC_FONT_KEY: &str = "SarasaGothicSC-Regular";

const SARASA_UI_BYTES: &[u8] = include_bytes!("../../assets/fonts/SarasaUiSC-Regular.ttf");
const SARASA_GOTHIC_BYTES: &[u8] =
    include_bytes!("../../assets/fonts/SarasaGothicSC-Regular.ttf");

fn is_valid_font_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    matches!(
        &bytes[..4],
        b"\x00\x01\x00\x00" | b"OTTO" | b"ttcf" | b"true" | b"typ1"
    )
}

/// Registers embedded Sarasa UI & Gothic SC font bytes into `FontDefinitions`,
/// placing `SarasaUiSC-Regular` first in `Proportional` and keeping `egui`'s
/// default monospace font first in `Monospace` with `SarasaGothicSC-Regular` as CJK fallback.
/// Safely skips empty or invalid font bytes without panicking.
pub fn apply_font_bytes(fonts: &mut FontDefinitions, ui_font: &[u8], gothic_font: &[u8]) {
    let ui_ok = if is_valid_font_bytes(ui_font) {
        fonts.font_data.insert(
            SARASA_UI_FONT_KEY.to_owned(),
            Arc::new(FontData::from_owned(ui_font.to_vec())),
        );
        true
    } else {
        eprintln!("Warning: invalid or empty {SARASA_UI_FONT_KEY} font bytes; skipping");
        false
    };

    let gothic_ok = if is_valid_font_bytes(gothic_font) {
        fonts.font_data.insert(
            SARASA_GOTHIC_FONT_KEY.to_owned(),
            Arc::new(FontData::from_owned(gothic_font.to_vec())),
        );
        true
    } else {
        eprintln!("Warning: invalid or empty {SARASA_GOTHIC_FONT_KEY} font bytes; skipping");
        false
    };

    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        let mut insert_idx = 0;
        if ui_ok {
            prop.insert(insert_idx, SARASA_UI_FONT_KEY.to_owned());
            insert_idx += 1;
        }
        if gothic_ok {
            prop.insert(insert_idx, SARASA_GOTHIC_FONT_KEY.to_owned());
        }
    }

    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        if gothic_ok {
            mono.push(SARASA_GOTHIC_FONT_KEY.to_owned());
        }
        if ui_ok {
            mono.push(SARASA_UI_FONT_KEY.to_owned());
        }
    }
}

/// Returns ordered modern sans-serif CJK font candidates for the current OS,
/// avoiding ultra-light or legacy serif/bitmap fonts.
pub fn platform_font_candidates() -> &'static [&'static str] {
    &[
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/STHeiti Medium.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/PingFang.ttc",
        #[cfg(target_os = "macos")]
        "/Library/Fonts/Arial Unicode.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\msyh.ttc",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\simhei.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ]
}

/// Builds `FontDefinitions` by probing `candidates`.
///
/// Places the CJK sans-serif font first in `Proportional` so mixed Latin/CJK
/// filenames share a single baseline and stroke weight, and appends a
/// baseline-tweaked CJK fallback to `Monospace` after `Hack`.
pub fn build_font_definitions(candidates: &[&str]) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    // Register Lucide icon font into its own dedicated FontFamily so it never
    // interferes with Latin/CJK text rendering.
    fonts.font_data.insert(
        LUCIDE_FONT_KEY.to_owned(),
        Arc::new(
            FontData::from_static(lucide_icons::LUCIDE_FONT_BYTES).tweak(FontTweak {
                scale: 1.0,
                y_offset_factor: -0.06,
                ..Default::default()
            }),
        ),
    );
    fonts.families.insert(
        FontFamily::Name(LUCIDE_FONT_KEY.into()),
        vec![LUCIDE_FONT_KEY.to_owned()],
    );

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let prop_data = FontData::from_owned(bytes.clone()).tweak(FontTweak {
                scale: 1.0,
                y_offset_factor: 0.12,
                ..Default::default()
            });
            let mono_data = FontData::from_owned(bytes).tweak(FontTweak {
                scale: 0.94,
                y_offset_factor: 0.14,
                ..Default::default()
            });

            fonts
                .font_data
                .insert(CJK_FONT_KEY.to_owned(), Arc::new(prop_data));
            fonts
                .font_data
                .insert(CJK_MONO_FONT_KEY.to_owned(), Arc::new(mono_data));

            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.insert(0, CJK_FONT_KEY.to_owned());
            }
            if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
                family.push(CJK_MONO_FONT_KEY.to_owned());
            }
            break;
        }
    }

    fonts
}

/// Configures CJK fallback fonts and harmonious typography sizing for `egui`.
pub fn setup_custom_fonts(ctx: &egui::Context) {
    let mut fonts = build_font_definitions(&[]);
    apply_font_bytes(&mut fonts, SARASA_UI_BYTES, SARASA_GOTHIC_BYTES);
    if !fonts.font_data.contains_key(SARASA_UI_FONT_KEY)
        && !fonts.font_data.contains_key(SARASA_GOTHIC_FONT_KEY)
    {
        fonts = build_font_definitions(platform_font_candidates());
    }
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.interact_size.y = 24.0;
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(13.5, FontFamily::Proportional),
        );
        style
            .text_styles
            .insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(17.0, FontFamily::Proportional),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn missing_font_paths_degrade_safely_without_panic() {
        let defs = build_font_definitions(&[
            "/nonexistent/path/to/MissingFont1.ttc",
            "/nonexistent/path/to/MissingFont2.ttf",
        ]);
        assert!(!defs.families[&FontFamily::Proportional].is_empty());
        assert!(!defs.families[&FontFamily::Monospace].is_empty());
        assert!(!defs.font_data.contains_key(CJK_FONT_KEY));
    }

    #[test]
    fn valid_font_file_attaches_to_both_proportional_and_monospace() {
        let dir = TempDir::new().expect("tempdir");
        let fake_font = dir.path().join("FakeSansCJK.ttf");
        std::fs::write(&fake_font, b"dummy-font-bytes").unwrap();

        let defs = build_font_definitions(&[fake_font.to_str().unwrap()]);
        assert!(defs.font_data.contains_key(CJK_FONT_KEY));
        assert!(defs.font_data.contains_key(CJK_MONO_FONT_KEY));
        assert_eq!(
            defs.families[&FontFamily::Proportional].first().map(String::as_str),
            Some(CJK_FONT_KEY)
        );
        assert!(defs.families[&FontFamily::Monospace].contains(&CJK_MONO_FONT_KEY.to_string()));
    }

    #[test]
    fn proportional_puts_sarasa_ui_first_and_gothic_second() {
        let mut defs = build_font_definitions(&[]);
        apply_font_bytes(&mut defs, SARASA_UI_BYTES, SARASA_GOTHIC_BYTES);

        let prop = &defs.families[&FontFamily::Proportional];
        assert_eq!(prop.first().map(String::as_str), Some(SARASA_UI_FONT_KEY));
        assert_eq!(prop.get(1).map(String::as_str), Some(SARASA_GOTHIC_FONT_KEY));
    }

    #[test]
    fn monospace_preserves_default_latin_first_and_appends_gothic_fallback() {
        let mut defs = build_font_definitions(&[]);
        let default_mono_first = defs.families[&FontFamily::Monospace]
            .first()
            .cloned()
            .expect("default monospace font");
        apply_font_bytes(&mut defs, SARASA_UI_BYTES, SARASA_GOTHIC_BYTES);

        let mono = &defs.families[&FontFamily::Monospace];
        assert_eq!(mono.first(), Some(&default_mono_first));
        assert_ne!(default_mono_first, SARASA_GOTHIC_FONT_KEY);
        assert_ne!(default_mono_first, SARASA_UI_FONT_KEY);
        assert!(mono.contains(&SARASA_GOTHIC_FONT_KEY.to_string()));
    }

    #[test]
    fn apply_font_bytes_degrades_safely_on_empty_or_corrupt_bytes_preserving_lucide() {
        let mut defs = build_font_definitions(&[]);
        let default_prop = defs.families[&FontFamily::Proportional].clone();
        let default_mono = defs.families[&FontFamily::Monospace].clone();

        apply_font_bytes(&mut defs, &[], b"corrupt-not-a-ttf");

        assert!(!defs.font_data.contains_key(SARASA_UI_FONT_KEY));
        assert!(!defs.font_data.contains_key(SARASA_GOTHIC_FONT_KEY));
        assert_eq!(defs.families[&FontFamily::Proportional], default_prop);
        assert_eq!(defs.families[&FontFamily::Monospace], default_mono);
        assert!(defs.font_data.contains_key(LUCIDE_FONT_KEY));
        assert_eq!(
            defs.families
                .get(&FontFamily::Name(LUCIDE_FONT_KEY.into()))
                .map(|v| v.as_slice()),
            Some(&[LUCIDE_FONT_KEY.to_string()][..])
        );
    }
}

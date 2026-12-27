use crate::state::persist::Language;

fn lang_id() -> egui::Id {
    egui::Id::unique("luna_ui_language")
}

/// Reads the currently active UI `Language` from `egui::Context` (defaults to `Language::ZhCn`).
pub fn current_language(ctx: &egui::Context) -> Language {
    ctx.data(|d| d.get_temp::<Language>(lang_id()))
        .unwrap_or_default()
}

/// Updates the active UI `Language` stored in `egui::Context`.
pub fn set_current_language(ctx: &egui::Context, lang: Language) {
    ctx.data_mut(|d| d.insert_temp(lang_id(), lang));
}

/// Selects `zh` or `en` using the explicit `Language`.
#[inline]
pub fn tr<'a>(lang: Language, zh: &'a str, en: &'a str) -> &'a str {
    match lang {
        Language::ZhCn => zh,
        Language::EnUs => en,
    }
}

/// Selects `zh` or `en` using the active language stored in `ctx`.
#[inline]
pub fn t<'a>(ctx: &egui::Context, zh: &'a str, en: &'a str) -> &'a str {
    tr(current_language(ctx), zh, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_language_is_chinese_and_switching_works() {
        let ctx = egui::Context::default();
        assert_eq!(Language::default(), Language::ZhCn);
        assert_eq!(current_language(&ctx), Language::ZhCn);
        assert_eq!(t(&ctx, "预览", "Preview"), "预览");

        set_current_language(&ctx, Language::EnUs);
        assert_eq!(current_language(&ctx), Language::EnUs);
        assert_eq!(t(&ctx, "预览", "Preview"), "Preview");
    }
}

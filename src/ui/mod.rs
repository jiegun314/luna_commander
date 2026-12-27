pub mod dialogs;
pub mod fonts;
pub mod function_bar;
pub mod i18n;
pub mod icons;
pub mod macos_menu;
pub mod menu_bar;
pub mod pane_view;
pub mod preview_panel;
pub mod search_panel;
pub mod shortcuts;
pub mod sidebar;
pub mod theme;

/// Creates a single-line `TextEdit` with vertically centered text and symmetric padding.
pub fn centered_singleline<'t>(text: &'t mut dyn egui::TextBuffer) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text)
        .align(egui::Align2::LEFT_CENTER)
        .margin(egui::Margin::symmetric(8, 5))
}

/// Renders a horizontal row where all widgets are vertically centered against `min_height`.
pub fn centered_row<R>(
    ui: &mut egui::Ui,
    min_height: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = min_height;
        ui.horizontal(add_contents)
    })
    .inner
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod io;
mod state;
mod ui;

use app::FileManagerApp;

fn main() -> eframe::Result<()> {
    ui::macos_menu::set_process_display_name();

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1120.0, 720.0])
        .with_min_inner_size([640.0, 420.0]);
    if let Some(icon) = ui::dialogs::load_app_icon_data() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Luna Commander",
        native_options,
        Box::new(|cc| {
            ui::fonts::setup_custom_fonts(&cc.egui_ctx);
            Ok(Box::new(FileManagerApp::new(cc)))
        }),
    )
}

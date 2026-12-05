mod app;
mod io;
mod state;
mod ui;

use app::FileManagerApp;

fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([640.0, 420.0]),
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

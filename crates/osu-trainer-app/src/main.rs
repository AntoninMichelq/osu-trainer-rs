// Pas de fenêtre de console sous Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod fonts;
mod settings_file;
mod state;
mod workers;

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")).ok();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("osu-trainer")
        .with_inner_size([540.0, 700.0])
        .with_min_inner_size([460.0, 600.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("osu-trainer", options, Box::new(|cc| Ok(Box::new(app::TrainerApp::new(cc)))))
}

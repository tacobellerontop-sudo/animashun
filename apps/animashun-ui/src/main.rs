//! `animashun-ui`: the settings app.
//!
//! A separate process launched from the tray and closed when you are
//! done, so it costs nothing the rest of the time. It edits the same
//! `config.toml` the core reads, then asks the core to reload.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod fonts;
#[cfg(windows)]
mod thumbs;

#[cfg(windows)]
fn main() -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Animashun settings")
            .with_inner_size([800.0, 640.0])
            .with_min_inner_size([560.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native("Animashun settings", options, Box::new(|cc| Ok(Box::new(app::Settings::load(&cc.egui_ctx)))))
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The settings app currently runs on Windows only. Edit config.toml directly instead.");
    std::process::exit(1);
}

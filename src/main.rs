//! TermOLine - a small serial terminal. Usage: `termoline [COMn]`

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autolog;
mod devices;
mod encoding;
mod hex;
mod link;
#[cfg(debug_assertions)]
mod screenshot;
mod search;
mod session;
mod settings;
mod view;

fn main() -> eframe::Result {
    let connect = std::env::args().nth(1).filter(|a| a.to_ascii_uppercase().starts_with("COM"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TermOLine")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([520.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native("TermOLine", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, connect)))))
}

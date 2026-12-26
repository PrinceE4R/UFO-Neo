mod app;
mod detector;
mod encoding;
mod image_cache;
mod metadata;
mod spring;
mod theme;
mod ui;
mod viewers;

use app::{load_window_icon, UfoApp};
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let initial_files: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Universal File Opener (UFO) - Neo")
        .with_inner_size([1360.0, 840.0])
        .with_min_inner_size([900.0, 580.0])
        .with_decorations(false)
        .with_drag_and_drop(true);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "UFO-Neo",
        options,
        Box::new(move |cc| Ok(Box::new(UfoApp::new(cc, initial_files)))),
    )
}

mod app;
mod detector;
mod encoding;
mod image_cache;
mod ipc;
mod metadata;
mod os_integration;
mod spring;
mod theme;
mod ui;
mod viewers;

use app::{load_window_icon, UfoApp};
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let mut new_window = false;
    let mut initial_files: Vec<PathBuf> = Vec::new();

    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--new-window" => new_window = true,
            "--register-open-with" => {
                match os_integration::register_open_with() {
                    Ok(msg) => println!("{}", msg),
                    Err(e) => eprintln!("Error: {}", e),
                }
                return Ok(());
            }
            "--unregister-open-with" => {
                match os_integration::unregister_open_with() {
                    Ok(msg) => println!("{}", msg),
                    Err(e) => eprintln!("Error: {}", e),
                }
                return Ok(());
            }
            _ => initial_files.push(PathBuf::from(arg)),
        }
    }

    // When opened via Explorer / Linux "Open With" (without --new-window),
    // route files to the default (primary) instance, or oldest running instance if primary closed!
    if !new_window && !initial_files.is_empty() {
        if ipc::try_forward_to_existing_instance(&initial_files) {
            return Ok(());
        }
    }

    let instance_server = ipc::InstanceServer::start(new_window);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Universal File Opener (UFO) - Neo")
        .with_inner_size([1360.0, 840.0])
        .with_min_inner_size([900.0, 580.0])
        .with_decorations(false)
        .with_drag_and_drop(true);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    wgpu_options.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    };

    eframe::run_native(
        "UFO-Neo",
        options,
        Box::new(move |cc| Ok(Box::new(UfoApp::new(cc, initial_files, instance_server)))),
    )
}

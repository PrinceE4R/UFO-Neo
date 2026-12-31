#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod detector;
mod encoding;
mod image_cache;
mod ipc;
mod metadata;
mod os_integration;
mod spring;
mod theme;
mod thumbnailer;
mod ui;
mod viewers;

use app::{load_window_icon, UfoApp};
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let mut new_window = false;
    let mut initial_seek: Option<f64> = None;
    let mut start_paused = false;
    let mut raw_paths: Vec<PathBuf> = Vec::new();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--new-window" => new_window = true,
            "--paused" => start_paused = true,
            "--max-file-mb" => {
                if let Some(val) = args.next() {
                    if let Ok(mb) = val.parse::<u64>() {
                        app::set_max_file_mb(mb);
                    }
                }
            }
            "--seek" => {
                if let Some(val) = args.next() {
                    if let Ok(s) = val.parse::<f64>() {
                        if s.is_finite() && s >= 0.0 {
                            initial_seek = Some(s);
                        }
                    }
                }
            }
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
            "--thumbnail" | "--thumbnail-bgra" => {
                let raw_bgra = arg == "--thumbnail-bgra";
                let Some(in_arg) = args.next() else {
                    std::process::exit(2);
                };
                let Some(out_arg) = args.next() else {
                    std::process::exit(2);
                };
                let size = args
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(256);
                match thumbnailer::run_thumbnail_cli(
                    &PathBuf::from(in_arg),
                    &PathBuf::from(out_arg),
                    size,
                    raw_bgra,
                ) {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        eprintln!("Thumbnail error: {}", e);
                        std::process::exit(1);
                    }
                }
            }
            _ => raw_paths.push(PathBuf::from(arg)),
        }
    }

    let initial_requests: Vec<ipc::OpenRequest> = raw_paths
        .into_iter()
        .enumerate()
        .map(|(i, path)| ipc::OpenRequest {
            path,
            seek_secs: if i == 0 { initial_seek } else { None },
            start_paused: if i == 0 { start_paused } else { false },
        })
        .collect();

    // When opened via Explorer / Linux "Open With" (without --new-window),
    // route files to the default (primary) instance, or oldest running instance if primary closed!
    if !new_window && !initial_requests.is_empty() {
        if ipc::try_forward_to_existing_instance(&initial_requests) {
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
        Box::new(move |cc| Ok(Box::new(UfoApp::new(cc, initial_requests, instance_server)))),
    )
}

pub mod archive_security_viewer;
pub mod audio_viewer;
pub mod binary_viewer;
pub mod data_viewer;
pub mod electronics_viewer;
pub mod font_viewer;
pub mod system_viewer;
pub mod office_convert;
pub mod office_viewer;
pub mod web_dev_viewer;
pub mod figma_decode;
pub mod media_probe;
pub mod video_crt_wgpu;
pub mod video_viewer;
pub mod html;
pub mod image_decode;
pub mod image_viewer;
pub mod log_viewer;
pub mod markdown;
pub mod markup;
pub mod cad_decode;
pub mod model3d_decode;
pub mod model3d_viewer;
pub mod model3d_wgpu;
pub mod pdf_viewer;
pub mod rtf;
pub mod structured;
pub mod text_common;
pub mod vector_decode;

use crate::detector::{FileFormat, TextKind};
use crate::image_cache::ImageCache;
use crate::theme::Palette;
use crate::viewers::text_common::{render_source_lines, TextViewOptions};
use eframe::egui::{self, CornerRadius, Margin, Stroke, Ui};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct ViewerAction {
    pub open_file: Option<PathBuf>,
}

/// Render the active tab's file content according to its detected format and view options.
pub fn render_document_body(
    ui: &mut Ui,
    full_path: &Path,
    format: &FileFormat,
    text_content: Option<&str>,
    lines: &[String],
    image_cache: &mut ImageCache,
    notebook_textures: &mut std::collections::HashMap<String, egui::TextureHandle>,
    opts: &mut TextViewOptions,
    p: &Palette,
) -> ViewerAction {
    let base_dir = full_path.parent().unwrap_or_else(|| Path::new("."));

    match format {
        FileFormat::Text { kind, language } => {
            let text = text_content.unwrap_or("");
            if opts.show_raw_source || !kind.has_rich_view() {
                let syntax = matches!(
                    kind,
                    TextKind::SourceCode
                        | TextKind::Markdown
                        | TextKind::Mdx
                        | TextKind::Html
                        | TextKind::Latex
                        | TextKind::Typst
                        | TextKind::Rtf
                        | TextKind::FictionBook
                        | TextKind::JupyterNotebook
                        | TextKind::HttpArchive
                        | TextKind::FeedXml
                        | TextKind::HttpRequest
                        | TextKind::JsonData
                );
                render_source_lines(ui, lines, language, opts, p, syntax);
                return ViewerAction::default();
            }

            match kind {
                TextKind::Markdown => {
                    markdown::render_markdown(ui, text, false, base_dir, image_cache, opts, p)
                }
                TextKind::Mdx => {
                    markdown::render_markdown(ui, text, true, base_dir, image_cache, opts, p)
                }
                TextKind::Html => {
                    html::render_html(ui, text, full_path, base_dir, image_cache, opts, p)
                }
                TextKind::Rst
                | TextKind::AsciiDoc
                | TextKind::OrgMode
                | TextKind::Wiki
                | TextKind::Latex
                | TextKind::Typst => {
                    markup::render_markup(ui, text, *kind, base_dir, image_cache, opts, p);
                    ViewerAction::default()
                }
                TextKind::Rtf => {
                    rtf::render_rtf(ui, text, opts, p);
                    ViewerAction::default()
                }
                TextKind::Log => {
                    log_viewer::render_log_viewer(ui, lines, opts, p);
                    ViewerAction::default()
                }
                TextKind::Email
                | TextKind::Mailbox
                | TextKind::VCard
                | TextKind::Calendar
                | TextKind::FictionBook
                | TextKind::WebArchive => {
                    structured::render_structured(ui, text, *kind, opts, p);
                    ViewerAction::default()
                }
                TextKind::JupyterNotebook => {
                    web_dev_viewer::render_jupyter_notebook(ui, text, p, notebook_textures);
                    ViewerAction::default()
                }
                TextKind::HttpArchive => {
                    web_dev_viewer::render_har_viewer(ui, text, p);
                    ViewerAction::default()
                }
                TextKind::FeedXml => {
                    web_dev_viewer::render_feed_viewer(ui, text, p);
                    ViewerAction::default()
                }
                TextKind::HttpRequest => {
                    web_dev_viewer::render_http_request_viewer(ui, text, p);
                    ViewerAction::default()
                }
                TextKind::JsonData => {
                    web_dev_viewer::render_json_rich_viewer(ui, text, p);
                    ViewerAction::default()
                }
                TextKind::PlainText | TextKind::Nfo | TextKind::SourceCode => {
                    let syntax = *kind == TextKind::SourceCode;
                    render_source_lines(ui, lines, language, opts, p, syntax);
                    ViewerAction::default()
                }
            }
        }
        FileFormat::Image { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — image data unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Model3D { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — 3D scene data unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Audio { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — audio player unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Video { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — video player unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Binary { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — binary inspector unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Data { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — data viewer unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Font { format_name } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — font specimen viewer unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Office { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — office document viewer unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::System { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — system inspector unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Electronics { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — electronics viewer unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::ArchiveSecurity { format_name, .. } => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} — archive/security viewer unavailable", format_name))
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::Pdf => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    egui::RichText::new("PDF DOCUMENT — data unavailable")
                        .monospace()
                        .size(13.0)
                        .color(p.text_secondary),
                );
            });
            ViewerAction::default()
        }
        FileFormat::UnsupportedPhase {
            category,
            format_name,
            planned_phase,
        } => {
            ui.centered_and_justified(|ui| {
                egui::Frame::new()
                    .fill(p.bg_surface)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(28))
                    .show(ui, |ui| {
                        ui.set_max_width(480.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(format!(" {} DETECTED ", category.to_uppercase()))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.on_accent)
                                    .background_color(p.accent)
                                    .strong(),
                            );
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new(format_name)
                                    .size(20.0)
                                    .color(p.text_primary)
                                    .strong(),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "UFO-Neo identified this file accurately via header & extension inspection. Full rendering is scheduled for {}.",
                                    planned_phase
                                ))
                                .size(13.5)
                                .color(p.text_secondary),
                            );
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new("Active Engines: Phase 1 (Text & HTML) · Phase 2 (Raster, PSD/ORA Layers & 3D HDR) · Phase 3 (Themed PDF) · Phase 4 (SVG/AI/EPS/Vector & Design) · Phase 5 (3D Models, Animations & Gaussian Splats).")
                                    .size(11.5)
                                    .monospace()
                                    .color(p.text_muted),
                            );
                        });
                    });
            });
            ViewerAction::default()
        }
    }
}

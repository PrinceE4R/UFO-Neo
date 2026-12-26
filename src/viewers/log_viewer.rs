use crate::theme::{pill_button, Palette};
use crate::viewers::text_common::{append_with_search_highlights, LogLevelFilter, TextViewOptions};
use eframe::egui::{self, Color32, FontId, Margin, ScrollArea, Ui};
use egui::text::LayoutJob;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetectedLevel {
    Error,
    Warn,
    Info,
    Debug,
    Plain,
}

fn classify_log_line(line: &str) -> DetectedLevel {
    let up = line.to_uppercase();
    if up.contains("FATAL") || up.contains("CRITICAL") || up.contains("ERROR") || up.contains("[ERR]") || up.contains("PANIC") {
        DetectedLevel::Error
    } else if up.contains("WARN") || up.contains("[WRN]") {
        DetectedLevel::Warn
    } else if up.contains("INFO") || up.contains("[INF]") {
        DetectedLevel::Info
    } else if up.contains("DEBUG") || up.contains("TRACE") || up.contains("[DBG]") {
        DetectedLevel::Debug
    } else {
        DetectedLevel::Plain
    }
}

/// Structured `.log` viewer with live severity filtering and color-coded lines.
pub fn render_log_viewer(
    ui: &mut Ui,
    lines: &[String],
    opts: &mut TextViewOptions,
    p: &Palette,
) {
    // Filter bar
    egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("LEVEL FILTER")
                        .monospace()
                        .size(11.0)
                        .color(p.text_muted),
                );
                ui.add_space(8.0);
                for lvl in [
                    LogLevelFilter::All,
                    LogLevelFilter::Error,
                    LogLevelFilter::Warn,
                    LogLevelFilter::Info,
                    LogLevelFilter::Debug,
                ] {
                    if pill_button(ui, lvl.label(), opts.log_filter == lvl, p).clicked() {
                        opts.log_filter = lvl;
                    }
                }
            });
        });

    let filtered: Vec<(usize, &String, DetectedLevel)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let lvl = classify_log_line(line);
            let keep = match opts.log_filter {
                LogLevelFilter::All => true,
                LogLevelFilter::Error => lvl == DetectedLevel::Error,
                LogLevelFilter::Warn => matches!(lvl, DetectedLevel::Error | DetectedLevel::Warn),
                LogLevelFilter::Info => lvl == DetectedLevel::Info,
                LogLevelFilter::Debug => lvl == DetectedLevel::Debug,
            };
            keep.then_some((i + 1, line, lvl))
        })
        .collect();

    let row_height = opts.font_size * 1.5;
    let gutter_w = 54.0;

    (if opts.wrap { ScrollArea::vertical() } else { ScrollArea::both() })
        .auto_shrink([false, false])
        .drag_to_scroll(false)
        .show_rows(ui, row_height, filtered.len(), |ui, range| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            for row in &filtered[range] {
                let (line_no, text, lvl) = *row;
                let (badge, color) = match lvl {
                    DetectedLevel::Error => ("ERR", p.status_error),
                    DetectedLevel::Warn => ("WRN", p.status_warn),
                    DetectedLevel::Info => ("INF", p.status_info),
                    DetectedLevel::Debug => ("DBG", p.text_muted),
                    DetectedLevel::Plain => ("   ", p.text_primary),
                };
                ui.horizontal(|ui| {
                    if opts.show_line_numbers {
                        ui.add_sized(
                            [gutter_w, row_height],
                            egui::Label::new(
                                egui::RichText::new(format!("{:>5}", line_no))
                                    .monospace()
                                    .size(opts.font_size * 0.85)
                                    .color(p.text_muted),
                            )
                            .selectable(false),
                        );
                    }
                    ui.label(
                        egui::RichText::new(badge)
                            .monospace()
                            .size(opts.font_size * 0.82)
                            .color(if lvl == DetectedLevel::Plain {
                                Color32::TRANSPARENT
                            } else {
                                color
                            })
                            .strong(),
                    );
                    let mut job = LayoutJob::default();
                    if !opts.wrap {
                        job.wrap.max_width = f32::INFINITY;
                    }
                    append_with_search_highlights(
                        &mut job,
                        text,
                        &opts.search_query,
                        FontId::monospace(opts.font_size),
                        color,
                        p,
                    );
                    ui.label(job);
                });
            }
        });
}

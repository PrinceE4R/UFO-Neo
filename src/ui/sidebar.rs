use crate::detector::FileFormat;
use crate::metadata::{format_number, FileMetadata};
use crate::theme::{
    display_font, paint_chamfered_frame, render_window_controls, Palette,
};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Margin, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use std::path::PathBuf;

pub struct SidebarActions {
    pub open_recent: Option<PathBuf>,
}

/// Render the signature right-hand UFO-Neo Inspector panel (SYSTEM on Landing, METADATA on active file)
/// with integrated frameless window controls, 90-degree rotated display typography, and technical telemetry rules.
pub fn render_sidebar(
    ui: &mut Ui,
    active_meta: Option<&FileMetadata>,
    active_format: Option<&FileFormat>,
    preview_lines: Option<&[String]>,
    recent_files: &[PathBuf],
    p: &Palette,
) -> SidebarActions {
    let mut actions = SidebarActions { open_recent: None };

    let full_rect = ui.available_rect_before_wrap();
    ui.painter()
        .rect_filled(full_rect, CornerRadius::ZERO, p.sidebar_bg);

    // Reserve right strip for the 90-degree clockwise rotated display header ("SYSTEM" / "METADATA")
    let vertical_strip_w = 34.0;
    let content_rect = Rect::from_min_max(
        full_rect.min,
        Pos2::new(full_rect.right() - vertical_strip_w, full_rect.bottom()),
    );

    // Drag strip at the very top of the sidebar (to the left of the window control buttons)
    let top_drag_rect = Rect::from_min_max(
        full_rect.min,
        Pos2::new(full_rect.right() - 110.0, full_rect.top() + 44.0),
    );
    let drag_resp = ui.interact(
        top_drag_rect,
        egui::Id::new("sidebar_window_drag"),
        Sense::click_and_drag(),
    );
    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag_resp.double_clicked() {
        let (is_max, is_fs) = ui.ctx().input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().fullscreen.unwrap_or(false),
            )
        });
        if is_fs {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        } else {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
        }
    }

    // Window controls positioned in the top-right corner of the sidebar (directly like the reference!)
    let controls_rect = Rect::from_min_max(
        Pos2::new(full_rect.right() - 108.0, full_rect.top() + 10.0),
        Pos2::new(full_rect.right() - 10.0, full_rect.top() + 38.0),
    );
    let mut controls_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(controls_rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    let hover_tint = if p.sidebar_fg == Color32::from_rgb(0x09, 0x09, 0x09) {
        Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 28)
    } else {
        Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 32)
    };
    render_window_controls(&mut controls_ui, p.sidebar_fg, hover_tint);

    // 90-degree clockwise rotated vertical display title ("SYSTEM" / "METADATA")
    let vertical_label = if active_meta.is_some() {
        "M E T A D A T A"
    } else {
        "S Y S T E M"
    };
    let galley = ui.painter().layout_no_wrap(
        vertical_label.to_string(),
        display_font(15.5),
        p.sidebar_fg,
    );
    let text_shape = egui::epaint::TextShape::new(
        Pos2::new(full_rect.right() - 8.0, full_rect.top() + 58.0),
        galley,
        p.sidebar_fg,
    )
    .with_angle(std::f32::consts::FRAC_PI_2);
    ui.painter().add(egui::Shape::Text(text_shape));

    // Main sidebar content area (starts below the top window-control strip)
    let inner_content_rect = Rect::from_min_max(
        Pos2::new(content_rect.left(), content_rect.top() + 44.0),
        content_rect.max,
    );
    let mut content_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_content_rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );

    egui::Frame::new()
        .inner_margin(Margin {
            left: 18,
            right: 12,
            top: 4,
            bottom: 4,
        })
        .show(&mut content_ui, |ui| {
            // Subtle slim dark floating scrollbar so it never draws a thick white bar over [FN]/[FT] tags
            ui.style_mut().spacing.scroll.floating = true;
            ui.style_mut().spacing.scroll.bar_width = 4.0;
            ui.style_mut().spacing.scroll.floating_width = 3.0;
            ui.visuals_mut().widgets.inactive.bg_fill =
                Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 55);
            ui.visuals_mut().widgets.hovered.bg_fill =
                Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 110);
            ui.visuals_mut().widgets.active.bg_fill =
                Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 150);

            draw_heavy_rule(ui, p.sidebar_rule);
            ui.add_space(10.0);

            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 0,
                            right: 8,
                            top: 0,
                            bottom: 0,
                        })
                        .show(ui, |ui| {
                            if let (Some(meta), Some(fmt)) = (active_meta, active_format) {
                                render_metadata_fields(ui, meta, fmt, preview_lines, p);
                            } else {
                                render_system_fields(ui, recent_files, &mut actions, p);
                            }
                            ui.add_space(12.0);
                        });
                });
        });

    actions
}

/// Render the signature chamfered lime collapse/expand handle tab seamlessly fused to the sidebar edge.
pub fn render_chamfered_toggle_tab(
    ctx: &egui::Context,
    sidebar_open: bool,
    sidebar_left_x: f32,
    p: &Palette,
) -> bool {
    let screen = ctx.screen_rect();
    let visible_w = 22.0;
    let overlap = if sidebar_open { 4.0 } else { 0.0 };
    let tab_w = visible_w + overlap;
    let tab_h = 64.0;
    let right_x = if sidebar_open {
        sidebar_left_x + overlap
    } else {
        screen.right()
    };
    let tab_rect = Rect::from_min_size(
        Pos2::new(right_x - tab_w, screen.center().y - tab_h * 0.5),
        Vec2::new(tab_w, tab_h),
    );

    let mut clicked = false;
    egui::Area::new(egui::Id::new("ufo_sidebar_chamfer_tab"))
        .order(egui::Order::Foreground)
        .fixed_pos(tab_rect.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(tab_w, tab_h), Sense::click());
            let bevel = 11.0;
            let pts = vec![
                Pos2::new(rect.right(), rect.top()),
                Pos2::new(rect.left(), rect.top() + bevel),
                Pos2::new(rect.left(), rect.bottom() - bevel),
                Pos2::new(rect.right(), rect.bottom()),
            ];
            let fill = if resp.hovered() {
                p.sidebar_bg.gamma_multiply(0.92)
            } else {
                p.sidebar_bg
            };
            ui.painter()
                .add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));

            let icon = if sidebar_open {
                egui_phosphor::regular::CARET_RIGHT
            } else {
                egui_phosphor::regular::CARET_LEFT
            };
            ui.painter().text(
                Pos2::new(rect.left() + visible_w * 0.5 + 1.0, rect.center().y),
                egui::Align2::CENTER_CENTER,
                icon,
                FontId::proportional(14.0),
                p.sidebar_fg,
            );

            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if sidebar_open {
                    "Collapse Inspector"
                } else {
                    "Expand Inspector"
                })
                .clicked()
            {
                clicked = true;
            }
        });

    clicked
}

fn render_system_fields(
    ui: &mut Ui,
    recent_files: &[PathBuf],
    actions: &mut SidebarActions,
    p: &Palette,
) {
    major_block(ui, "STATUS", "IDLE / READY", p);
    major_block(ui, "ENGINE", "UFO NEO v0.1 // PHASE 1", p);

    ui.label(
        egui::RichText::new("RECENT FILES")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    if recent_files.is_empty() {
        ui.label(
            egui::RichText::new("NO RECENT FILES YET")
                .monospace()
                .size(11.5)
                .color(p.sidebar_muted),
        );
        ui.add_space(6.0);
    } else {
        let count = recent_files.len().min(5);
        for (i, path) in recent_files.iter().take(count).enumerate() {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("FILE")
                .to_uppercase();
            let resp = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(truncate_end(&name, 26))
                            .size(12.5)
                            .color(p.sidebar_fg)
                            .strong(),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(path.display().to_string());
            if resp.clicked() {
                actions.open_recent = Some(path.clone());
            }
            if i + 1 < count {
                draw_tagged_subrule(ui, &format!("[{:02}]", i + 1), p);
            } else {
                ui.add_space(6.0);
            }
        }
    }
    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(10.0);

    ui.label(
        egui::RichText::new("SYSTEM ARCHITECTURE")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    let arch = [
        ("AUTO-DETECT FORMAT", "[MAG]"),
        ("NATIVE EGUI ENGINE", "[GPU]"),
        ("LOCAL IMAGE & LINK RESOLVER", "[IO]"),
        ("20 TEXT & HTML FORMATS", "[P1]"),
    ];
    for (idx, (item, tag)) in arch.iter().enumerate() {
        ui.label(
            egui::RichText::new(*item)
                .size(12.0)
                .color(p.sidebar_fg)
                .strong(),
        );
        if idx + 1 < arch.len() {
            draw_tagged_subrule(ui, tag, p);
        }
    }

    ui.add_space(20.0);

    // Chamfered system status card at bottom
    let card_w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 102.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        paint_chamfered_frame(
            painter,
            rect,
            18.0,
            Color32::TRANSPARENT,
            Stroke::new(1.5, p.sidebar_fg),
        );
        paint_chamfered_frame(
            painter,
            rect.shrink(4.0),
            15.0,
            Color32::TRANSPARENT,
            Stroke::new(0.8, p.sidebar_subrule),
        );
        let clipped = painter.with_clip_rect(rect.shrink(8.0));
        clipped.text(
            Pos2::new(rect.center().x, rect.top() + 36.0),
            egui::Align2::CENTER_CENTER,
            egui_phosphor::regular::FILE_CODE,
            FontId::proportional(28.0),
            p.sidebar_fg,
        );
        clipped.text(
            Pos2::new(rect.left() + 14.0, rect.bottom() - 18.0),
            egui::Align2::LEFT_CENTER,
            "SYSTEM STATE // ACTIVE",
            FontId::monospace(9.5),
            p.sidebar_fg,
        );
    }
}

fn render_metadata_fields(
    ui: &mut Ui,
    meta: &FileMetadata,
    fmt: &FileFormat,
    preview_lines: Option<&[String]>,
    p: &Palette,
) {
    tagged_meta_row(ui, "FILE NAME", &meta.file_name.to_uppercase(), "[FN]", p);
    tagged_meta_row(ui, "FILE TYPE", &fmt.type_label(&meta.extension), "[FT]", p);
    tagged_meta_row(ui, "LANGUAGE", &fmt.language_label(), "[LG]", p);
    tagged_meta_row(ui, "ENCODING", &meta.encoding.to_uppercase(), "[ENC]", p);
    tagged_meta_row(ui, "LINE ENDINGS", &meta.line_endings, "[EOF]", p);

    ui.columns(2, |cols| {
        cols[0].label(
            egui::RichText::new("LINES")
                .size(10.0)
                .color(p.sidebar_muted)
                .strong(),
        );
        cols[0].label(
            egui::RichText::new(format!("{} LINES", format_number(meta.line_count)))
                .size(12.0)
                .color(p.sidebar_fg)
                .strong(),
        );

        cols[1].label(
            egui::RichText::new("CHARACTERS")
                .size(10.0)
                .color(p.sidebar_muted)
                .strong(),
        );
        cols[1].label(
            egui::RichText::new(format_number(meta.char_count))
                .size(12.0)
                .color(p.sidebar_fg)
                .strong(),
        );
    });
    draw_tagged_subrule(ui, "[CNT]", p);

    tagged_meta_row(ui, "FILE SIZE", &meta.size_human, "[SZ]", p);
    tagged_meta_row(ui, "MODIFIED", &meta.modified, "[TS]", p);
    tagged_meta_row(ui, "DIRECTORY", &meta.directory, "[DIR]", p);

    ui.label(
        egui::RichText::new("SHA-256")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.label(
        egui::RichText::new(&meta.sha256)
            .monospace()
            .size(9.5)
            .color(p.sidebar_fg),
    );
    ui.add_space(12.0);

    // Chamfered Live Minimap card with double-line bevel frame & strict clipping
    let card_w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 128.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        paint_chamfered_frame(
            painter,
            rect,
            16.0,
            Color32::from_rgb(0x0B, 0x0B, 0x0B),
            Stroke::new(1.5, p.sidebar_fg),
        );

        let clipped = painter.with_clip_rect(rect.shrink(6.0));
        if let Some(lines) = preview_lines {
            let mut y = rect.top() + 12.0;
            for line in lines.iter().take(15) {
                if y > rect.bottom() - 34.0 {
                    break;
                }
                let snippet: String = line.chars().take(42).collect();
                clipped.text(
                    Pos2::new(rect.left() + 14.0, y),
                    egui::Align2::LEFT_TOP,
                    snippet,
                    FontId::monospace(6.0),
                    p.accent.gamma_multiply(0.82),
                );
                y += 5.4;
            }
        }

        clipped.text(
            Pos2::new(rect.left() + 12.0, rect.bottom() - 22.0),
            egui::Align2::LEFT_CENTER,
            "MINIMAP",
            FontId::monospace(8.5),
            Color32::from_rgb(0x90, 0x90, 0x90),
        );
        let short_name = truncate_end(&meta.file_name.to_uppercase(), 26);
        clipped.text(
            Pos2::new(rect.left() + 12.0, rect.bottom() - 10.0),
            egui::Align2::LEFT_CENTER,
            short_name,
            FontId::monospace(9.0),
            Color32::WHITE,
        );
    }
}

fn major_block(ui: &mut Ui, label: &str, value: &str, p: &Palette) {
    ui.label(
        egui::RichText::new(label)
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.label(
        egui::RichText::new(value)
            .size(12.5)
            .color(p.sidebar_fg)
            .strong(),
    );
    ui.add_space(6.0);
    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(10.0);
}

fn tagged_meta_row(ui: &mut Ui, label: &str, value: &str, tag: &str, p: &Palette) {
    ui.label(
        egui::RichText::new(label)
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.label(
        egui::RichText::new(value)
            .size(12.0)
            .color(p.sidebar_fg)
            .strong(),
    );
    draw_tagged_subrule(ui, tag, p);
}

fn draw_heavy_rule(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.5), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, color);
}

/// Thin technical divider with a tiny right-aligned bracketed tag (e.g. `─────────── [01]`).
fn draw_tagged_subrule(ui: &mut Ui, tag: &str, p: &Palette) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 12.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let tag_w = 28.0;
        let y = rect.center().y;
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right() - tag_w - 4.0, y)],
            Stroke::new(0.8, p.sidebar_subrule),
        );
        painter.text(
            Pos2::new(rect.right(), y),
            egui::Align2::RIGHT_CENTER,
            tag,
            FontId::monospace(8.0),
            p.sidebar_muted,
        );
    }
    ui.add_space(2.0);
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", head)
    }
}

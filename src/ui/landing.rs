use crate::theme::{badge_pill, display_font, pill_button, styled_text_input, Palette};
use eframe::egui::{self, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2};

pub struct LandingActions {
    pub choose_file: bool,
    pub open_pasted_path: Option<String>,
}

/// Render the UFO-Neo Landing screen with display typography, Phosphor icons, drop zone, and centered format pills.
pub fn render_landing(
    ui: &mut Ui,
    paste_mode: &mut bool,
    paste_input: &mut String,
    error_banner: Option<&str>,
    p: &Palette,
) -> LandingActions {
    let mut actions = LandingActions {
        choose_file: false,
        open_pasted_path: None,
    };

    ui.vertical_centered(|ui| {
        let top_pad = ((ui.available_height() - 390.0) * 0.42).max(24.0);
        ui.add_space(top_pad);

        ui.label(
            egui::RichText::new("OPEN ANYTHING")
                .font(display_font(44.0))
                .color(p.text_primary),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "PHASE 3  //  WGPU ENGINE · TEXT, IMAGES, 3D HDR & THEMED PDF VIEWER",
            )
            .monospace()
            .size(11.0)
            .color(p.text_muted),
        );
        ui.add_space(26.0);

        let box_width = ui.available_width().min(620.0).max(320.0);
        let box_height = if *paste_mode { 226.0 } else { 190.0 };
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(box_width, box_height), Sense::hover());

        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(14), p.bg_surface);
            if let Some(pointer) = ui.ctx().input(|i| i.pointer.hover_pos()) {
                if rect.contains(pointer) {
                    let clipped = painter.with_clip_rect(rect);
                    clipped.circle_filled(
                        pointer,
                        115.0,
                        egui::Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 14),
                    );
                    clipped.circle_filled(
                        pointer,
                        56.0,
                        egui::Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 20),
                    );
                    ui.ctx().request_repaint();
                }
            }
            paint_dashed_rect(painter, rect, 8.0, 6.0, Stroke::new(1.5, p.border_strong));

            // Crisp Phosphor upload icon
            painter.text(
                Pos2::new(rect.center().x, rect.top() + 44.0),
                egui::Align2::CENTER_CENTER,
                egui_phosphor::regular::FILE_ARROW_UP,
                egui::FontId::proportional(36.0),
                p.text_secondary,
            );
        }

        let inner_rect = rect.shrink2(Vec2::new(24.0, 16.0));
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner_rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        child_ui.add_space(62.0);
        child_ui.label(
            egui::RichText::new("DRAG & DROP ANY FILE HERE")
                .size(14.5)
                .color(p.text_primary)
                .strong(),
        );
        child_ui.add_space(16.0);

        child_ui.horizontal(|ui| {
            let total_btn_w = 290.0;
            let side = ((ui.available_width() - total_btn_w) * 0.5).max(0.0);
            ui.add_space(side);
            let choose_lbl = format!("  {} CHOOSE FILE  ", egui_phosphor::regular::FOLDER_OPEN);
            if pill_button(ui, &choose_lbl, true, p).clicked() {
                actions.choose_file = true;
            }
            ui.add_space(10.0);
            let paste_lbl = format!("  {} PASTE PATH  ", egui_phosphor::regular::LINK);
            if pill_button(ui, &paste_lbl, *paste_mode, p).clicked() {
                *paste_mode = !*paste_mode;
            }
        });

        if *paste_mode {
            child_ui.add_space(14.0);
            child_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let input_w = (ui.available_width() - 92.0).max(180.0);
                let resp = styled_text_input(
                    ui,
                    paste_input,
                    "Paste absolute file path and press Enter...",
                    input_w,
                    false,
                    p,
                );
                let enter_pressed =
                    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if enter_pressed || pill_button(ui, "  OPEN  ", true, p).clicked() {
                    let cleaned = paste_input.trim().trim_matches('"').to_string();
                    if !cleaned.is_empty() {
                        actions.open_pasted_path = Some(cleaned);
                    }
                }
            });
        }

        let _ = response;

        if let Some(err) = error_banner {
            ui.add_space(14.0);
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0, p.status_error))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(err)
                            .size(12.0)
                            .color(p.status_error)
                            .monospace(),
                    );
                });
        }

        ui.add_space(24.0);

        let row1 = ["PDF (THEMED FILTER)", "PNG / JPG / AVIF / JXL", "PSD / ORA / KRA LAYERS", "EXR / HDR 3D VIEW"];
        let row2 = ["MARKDOWN / MDX / HTML", "RTF / TEX / RST / ORG", "LOGS / NFO / EML / VCF", "SOURCE CODE"];

        for row in [row1, row2] {
            let approx_w: f32 = row
                .iter()
                .map(|s| s.len() as f32 * 7.2 + 26.0)
                .sum::<f32>()
                + (row.len().saturating_sub(1) as f32 * 8.0);
            ui.horizontal(|ui| {
                let pad = ((ui.available_width() - approx_w) * 0.5).max(0.0);
                ui.add_space(pad);
                for label in row {
                    badge_pill(ui, label, p);
                }
            });
            ui.add_space(6.0);
        }
    });

    actions
}

fn paint_dashed_rect(painter: &egui::Painter, rect: Rect, dash: f32, gap: f32, stroke: Stroke) {
    let inset = rect.shrink(1.0);
    let mut x = inset.left() + 10.0;
    while x < inset.right() - 10.0 {
        let x2 = (x + dash).min(inset.right() - 10.0);
        painter.line_segment([Pos2::new(x, inset.top()), Pos2::new(x2, inset.top())], stroke);
        painter.line_segment(
            [Pos2::new(x, inset.bottom()), Pos2::new(x2, inset.bottom())],
            stroke,
        );
        x += dash + gap;
    }
    let mut y = inset.top() + 10.0;
    while y < inset.bottom() - 10.0 {
        let y2 = (y + dash).min(inset.bottom() - 10.0);
        painter.line_segment([Pos2::new(inset.left(), y), Pos2::new(inset.left(), y2)], stroke);
        painter.line_segment(
            [Pos2::new(inset.right(), y), Pos2::new(inset.right(), y2)],
            stroke,
        );
        y += dash + gap;
    }
}

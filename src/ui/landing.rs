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
                "PHASE 5  //  WGPU ENGINE · TEXT, RASTER/HDR, VECTOR/DESIGN & THEMED PDF",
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
            paint_dashed_rounded_rect(
                painter,
                rect,
                14.0,
                8.0,
                6.0,
                Stroke::new(1.5_f32, p.border_strong),
            );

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
                .stroke(Stroke::new(1.0_f32, p.status_error))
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

        let row1 = [
            "SVG / SVGZ / AI / EPS / PS",
            "SKETCH / FIG / CDR / AFFINITY",
            "ICNS / CUR / ANI / XPM / EMF",
            "PDF (THEMED FILTER)",
        ];
        let row2 = [
            "PNG / JPG / AVIF / JXL",
            "PSD / ORA / KRA / EXR 3D",
            "MARKDOWN / HTML / RTF / TEX",
            "LOGS / EML / SOURCE CODE",
        ];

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

/// Draw a continuous dashed rounded-rectangle border that wraps smoothly around all 4 rounded corners.
fn paint_dashed_rounded_rect(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    dash: f32,
    gap: f32,
    stroke: Stroke,
) {
    let inset = rect.shrink(1.0);
    let r = radius
        .min(inset.width() * 0.5)
        .min(inset.height() * 0.5)
        .max(1.0);

    // Build a dense closed polyline tracing the entire rounded rectangle perimeter clockwise
    let arc_steps = 10usize;
    let mut poly: Vec<Pos2> = Vec::with_capacity(arc_steps * 4 + 5);

    let push_arc = |pts: &mut Vec<Pos2>, cx: f32, cy: f32, a0: f32, a1: f32| {
        for i in 0..=arc_steps {
            let t = i as f32 / arc_steps as f32;
            let a = a0 + (a1 - a0) * t;
            pts.push(Pos2::new(cx + r * a.cos(), cy + r * a.sin()));
        }
    };

    use std::f32::consts::{FRAC_PI_2, PI};
    // Top-right corner (-PI/2 -> 0)
    push_arc(&mut poly, inset.right() - r, inset.top() + r, -FRAC_PI_2, 0.0);
    // Bottom-right corner (0 -> PI/2)
    push_arc(&mut poly, inset.right() - r, inset.bottom() - r, 0.0, FRAC_PI_2);
    // Bottom-left corner (PI/2 -> PI)
    push_arc(&mut poly, inset.left() + r, inset.bottom() - r, FRAC_PI_2, PI);
    // Top-left corner (PI -> 3*PI/2)
    push_arc(
        &mut poly,
        inset.left() + r,
        inset.top() + r,
        PI,
        PI + FRAC_PI_2,
    );
    // Close back to start of top edge
    if let Some(&first) = poly.first() {
        poly.push(first);
    }

    // Walk perimeter by arc-length and emit crisp dash polylines
    let period = (dash + gap).max(2.0);
    let mut dist = 0.0f32;
    let mut current_dash: Vec<Pos2> = Vec::new();

    for seg in poly.windows(2) {
        let p0 = seg[0];
        let p1 = seg[1];
        let seg_len = p0.distance(p1);
        if seg_len < 1e-4 {
            continue;
        }
        let dir = (p1 - p0) / seg_len;
        let mut t = 0.0f32;

        while t < seg_len {
            let phase = dist % period;
            let in_dash = phase < dash;
            let remain_in_phase = if in_dash {
                dash - phase
            } else {
                period - phase
            };
            let step = remain_in_phase.min(seg_len - t);
            let a = p0 + dir * t;
            let b = p0 + dir * (t + step);

            if in_dash {
                if current_dash.is_empty() {
                    current_dash.push(a);
                }
                current_dash.push(b);
                if (phase + step) >= dash - 1e-3 {
                    if current_dash.len() >= 2 {
                        painter.add(egui::Shape::line(
                            std::mem::take(&mut current_dash),
                            stroke,
                        ));
                    } else {
                        current_dash.clear();
                    }
                }
            }

            t += step;
            dist += step;
        }
    }

    if current_dash.len() >= 2 {
        painter.add(egui::Shape::line(current_dash, stroke));
    }
}

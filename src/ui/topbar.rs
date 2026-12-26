use crate::detector::FileFormat;
use crate::metadata::{format_number, FileMetadata};
use crate::spring::track_tooltip;
use crate::theme::{
    badge_pill, color_to_hex, display_font, parse_hex_color, pill_button, pill_toggle,
    render_window_controls, styled_text_input, ColorSlot, Palette, ThemeConfig, ThemeMode,
    ACCENT_PRESETS, DEFAULT_DARK_MAJOR, DEFAULT_DARK_MINOR, DEFAULT_LIGHT_MAJOR,
    DEFAULT_LIGHT_MINOR, MINOR_DARK_PRESETS, MINOR_LIGHT_PRESETS,
};
use crate::viewers::image_decode::LoadedImage;
use crate::viewers::image_viewer::{ImageScaleMode, ImageViewOptions};
use crate::viewers::pdf_viewer::{LoadedPdf, PdfColorFilter, PdfScaleMode, PdfViewOptions};
use crate::viewers::text_common::{count_search_matches, TextViewOptions};
use eframe::egui::{
    self, color_picker, Color32, CornerRadius, Margin, Pos2, Sense, Stroke, StrokeKind,
    TextureHandle, Ui, Vec2,
};

pub struct TopBarActions {
    pub select_tab: Option<usize>,
    pub close_tab: Option<usize>,
    pub open_new_file: bool,
    pub go_home: bool,
    pub toggle_theme: bool,
    pub toggle_color_picker: bool,
    pub toggle_fullscreen: bool,
}

pub struct TabDescriptor<'a> {
    pub title: &'a str,
    pub active: bool,
}

/// Top frameless header bar with draggable title region, UFO icon + "UNIVERSAL FILE OPENER" display text,
/// theme color picker pill, Dark/Light toggle, Fullscreen button, and pill tab strip.
pub fn render_topbar(
    ui: &mut Ui,
    logo: Option<&TextureHandle>,
    active_path: Option<&str>,
    tabs: &[TabDescriptor<'_>],
    theme_cfg: &ThemeConfig,
    color_picker_open: bool,
    sidebar_open: bool,
    p: &Palette,
) -> TopBarActions {
    let mut actions = TopBarActions {
        select_tab: None,
        close_tab: None,
        open_new_file: false,
        go_home: false,
        toggle_theme: false,
        toggle_color_picker: false,
        toggle_fullscreen: false,
    };

    let ctx = ui.ctx().clone();
    let is_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 11))
        .show(ui, |ui| {
            // Row 1: Brand Logo + "UNIVERSAL FILE OPENER" + Draggable middle spacer + Right Controls
            let row_resp = ui.horizontal(|ui| {
                // Clickable brand block (icon tinted with accent + "UNIVERSAL FILE OPENER" in display font)
                let brand_resp = ui
                    .horizontal(|ui| {
                        if let Some(tex) = logo {
                            let img = egui::Image::new(tex)
                                .fit_to_exact_size(Vec2::new(30.0, 19.0))
                                .tint(p.accent);
                            ui.add(img);
                            ui.add_space(8.0);
                        }
                        ui.label(
                            egui::RichText::new("UNIVERSAL FILE OPENER")
                                .font(display_font(14.0))
                                .color(p.accent_text),
                        );
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Return to Home");

                if brand_resp.clicked() {
                    actions.go_home = true;
                }

                if let Some(path) = active_path {
                    ui.add_space(10.0);
                    let display_path = truncate_path(path, 44);
                    ui.label(
                        egui::RichText::new(format!("//  {}", display_path.to_uppercase()))
                            .monospace()
                            .size(11.0)
                            .color(p.text_secondary),
                    )
                    .on_hover_text(path);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // When the right sidebar is collapsed, show native window controls right here
                    if !sidebar_open {
                        render_window_controls(ui, p.text_primary, p.bg_surface_alt);
                        ui.add_space(6.0);
                    }

                    // Fullscreen (F11) icon button
                    let fs_icon = if is_fullscreen {
                        egui_phosphor::regular::CORNERS_IN
                    } else {
                        egui_phosphor::regular::CORNERS_OUT
                    };
                    let fs_resp = pill_button(ui, fs_icon, is_fullscreen, p);
                    track_tooltip(&fs_resp, "FULLSCREEN (F11)");
                    if fs_resp.clicked() {
                        actions.toggle_fullscreen = true;
                    }

                    // Dark / Light mode toggle with Phosphor Sun / Moon icon
                    let theme_label = match theme_cfg.mode {
                        ThemeMode::Dark => format!("{} DARK", egui_phosphor::regular::MOON),
                        ThemeMode::Light => format!("{} LIGHT", egui_phosphor::regular::SUN),
                    };
                    let theme_resp = pill_button(ui, &theme_label, false, p);
                    track_tooltip(&theme_resp, "SWITCH DARK / LIGHT");
                    if theme_resp.clicked() {
                        actions.toggle_theme = true;
                    }

                    // Dual Major + Minor Theme Color Picker Pill
                    let col_resp = accent_picker_pill(
                        ui,
                        theme_cfg.active_major(),
                        theme_cfg.active_minor(),
                        color_picker_open,
                        p,
                    );
                    track_tooltip(&col_resp, "MAJOR & MINOR COLORS");
                    if col_resp.clicked() {
                        actions.toggle_color_picker = true;
                    }

                    // Remaining middle header space acts as a native frameless window drag handle
                    let drag_w = ui.available_width().max(16.0);
                    let (_, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(drag_w, 28.0), Sense::click_and_drag());
                    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        let (is_max, is_fs) = ctx.input(|i| {
                            (
                                i.viewport().maximized.unwrap_or(false),
                                i.viewport().fullscreen.unwrap_or(false),
                            )
                        });
                        if is_fs {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                        }
                    }
                });
            });
            let _ = row_resp;

            // Row 2: Pill Tab Strip (shown when at least one file is open)
            if !tabs.is_empty() {
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    for (idx, tab) in tabs.iter().enumerate() {
                        let (fill, fg, stroke) = if tab.active {
                            (p.accent, p.on_accent, Stroke::new(1.0, p.accent))
                        } else {
                            (p.bg_surface, p.text_primary, Stroke::new(1.0, p.border_strong))
                        };

                        egui::Frame::new()
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(Margin::symmetric(12, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let lbl = ui
                                        .add(
                                            egui::Label::new(
                                                egui::RichText::new(tab.title.to_uppercase())
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(fg)
                                                    .strong(),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if lbl.clicked() {
                                        actions.select_tab = Some(idx);
                                    }

                                    ui.add_space(4.0);
                                    let close = ui
                                        .add(
                                            egui::Label::new(
                                                egui::RichText::new(egui_phosphor::regular::X)
                                                    .size(12.0)
                                                    .color(fg),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if close.clicked() {
                                        actions.close_tab = Some(idx);
                                    }
                                });
                            });
                    }

                    if pill_button(ui, egui_phosphor::regular::PLUS, false, p)
                        .on_hover_text("Open another file (Ctrl+O)")
                        .clicked()
                    {
                        actions.open_new_file = true;
                    }
                });
            }
        });

    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    actions
}

fn accent_picker_pill(
    ui: &mut Ui,
    major: Color32,
    minor: Color32,
    open: bool,
    p: &Palette,
) -> egui::Response {
    let hex = color_to_hex(major);
    let desired = Vec2::new(116.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let border = if open || resp.hovered() {
            p.accent
        } else {
            p.border_strong
        };
        painter.rect(
            rect,
            CornerRadius::same(14),
            p.bg_surface,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        // Major swatch dot
        painter.circle_filled(Pos2::new(rect.left() + 14.0, rect.center().y), 6.0, major);
        // Minor swatch dot with subtle ring
        let minor_c = Pos2::new(rect.left() + 28.0, rect.center().y);
        painter.circle_filled(minor_c, 6.0, minor);
        painter.circle_stroke(minor_c, 6.0, Stroke::new(1.0, p.border_strong));
        painter.text(
            Pos2::new(rect.left() + 41.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            hex,
            egui::FontId::monospace(11.0),
            p.text_primary,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Floating Theme Color Picker panel supporting independent Dark/Light Major (Accent) and Minor (Canvas) colors.
pub fn render_color_picker_window(
    ctx: &egui::Context,
    open: &mut bool,
    theme_cfg: &mut ThemeConfig,
    color_slot: &mut ColorSlot,
    hex_buf: &mut String,
    p: &Palette,
) -> bool {
    let mut changed = false;
    if !*open {
        return false;
    }

    egui::Window::new(format!("{} THEME & COLORS", egui_phosphor::regular::PALETTE))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-324.0, 56.0))
        .show(ctx, |ui| {
            ui.set_width(278.0);

            // Row 1: Dark / Light Mode
            ui.horizontal(|ui| {
                let dark_lbl = format!("{} DARK", egui_phosphor::regular::MOON);
                let light_lbl = format!("{} LIGHT", egui_phosphor::regular::SUN);
                if pill_button(ui, &dark_lbl, theme_cfg.mode == ThemeMode::Dark, p).clicked() {
                    theme_cfg.mode = ThemeMode::Dark;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                    changed = true;
                }
                if pill_button(ui, &light_lbl, theme_cfg.mode == ThemeMode::Light, p).clicked() {
                    theme_cfg.mode = ThemeMode::Light;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                    changed = true;
                }
            });

            ui.add_space(8.0);

            // Row 2: Major (Accent/Sidebar) vs Minor (Canvas/Background) selector
            ui.horizontal(|ui| {
                if pill_button(ui, "MAJOR (ACCENT)", *color_slot == ColorSlot::Major, p).clicked() {
                    *color_slot = ColorSlot::Major;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                }
                if pill_button(ui, "MINOR (CANVAS)", *color_slot == ColorSlot::Minor, p).clicked() {
                    *color_slot = ColorSlot::Minor;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                }
            });

            ui.add_space(10.0);
            let slot_caption = match (theme_cfg.mode, *color_slot) {
                (ThemeMode::Dark, ColorSlot::Major) => "DARK · MAJOR COLOR (ACCENT & PANEL)",
                (ThemeMode::Dark, ColorSlot::Minor) => "DARK · MINOR COLOR (CANVAS & SURFACE)",
                (ThemeMode::Light, ColorSlot::Major) => "LIGHT · MAJOR COLOR (ACCENT & PANEL)",
                (ThemeMode::Light, ColorSlot::Minor) => "LIGHT · MINOR COLOR (CANVAS & SURFACE)",
            };
            ui.label(
                egui::RichText::new(slot_caption)
                    .monospace()
                    .size(10.0)
                    .color(p.text_muted),
            );
            ui.add_space(6.0);

            let presets = match (theme_cfg.mode, *color_slot) {
                (_, ColorSlot::Major) => ACCENT_PRESETS,
                (ThemeMode::Dark, ColorSlot::Minor) => MINOR_DARK_PRESETS,
                (ThemeMode::Light, ColorSlot::Minor) => MINOR_LIGHT_PRESETS,
            };

            ui.horizontal_wrapped(|ui| {
                for (name, preset) in presets {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
                    let is_sel = theme_cfg.active_slot(*color_slot) == *preset;
                    ui.painter().circle_filled(rect.center(), 10.0, *preset);
                    ui.painter()
                        .circle_stroke(rect.center(), 10.0, Stroke::new(1.0, p.border_strong));
                    if is_sel {
                        ui.painter().circle_stroke(
                            rect.center(),
                            11.5,
                            Stroke::new(2.0, p.text_primary),
                        );
                    }
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    track_tooltip(&resp, name);
                    if resp.clicked() {
                        *theme_cfg.active_slot_mut(*color_slot) = *preset;
                        *hex_buf = color_to_hex(*preset);
                        changed = true;
                    }
                }
            });

            ui.add_space(10.0);

            let mut active = theme_cfg.active_slot(*color_slot);
            if color_picker::color_picker_color32(ui, &mut active, color_picker::Alpha::Opaque) {
                *theme_cfg.active_slot_mut(*color_slot) = active;
                *hex_buf = color_to_hex(active);
                changed = true;
            }

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("HEX")
                        .monospace()
                        .size(11.0)
                        .color(p.text_secondary),
                );
                let resp = styled_text_input(ui, hex_buf, "#C8FD01", 104.0, true, p);
                if resp.changed() {
                    if let Some(parsed) = parse_hex_color(hex_buf) {
                        *theme_cfg.active_slot_mut(*color_slot) = parsed;
                        changed = true;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pill_button(ui, "RESET", false, p).clicked() {
                        match (theme_cfg.mode, *color_slot) {
                            (ThemeMode::Dark, ColorSlot::Major) => {
                                theme_cfg.dark_major = DEFAULT_DARK_MAJOR
                            }
                            (ThemeMode::Dark, ColorSlot::Minor) => {
                                theme_cfg.dark_minor = DEFAULT_DARK_MINOR
                            }
                            (ThemeMode::Light, ColorSlot::Major) => {
                                theme_cfg.light_major = DEFAULT_LIGHT_MAJOR
                            }
                            (ThemeMode::Light, ColorSlot::Minor) => {
                                theme_cfg.light_minor = DEFAULT_LIGHT_MINOR
                            }
                        }
                        *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                        changed = true;
                    }
                });
            });
        });

    changed
}

/// Bottom viewer status & controls bar (shown when viewing an open file).
#[allow(clippy::too_many_arguments)]
pub fn render_bottom_bar(
    ui: &mut Ui,
    meta: &FileMetadata,
    format: &FileFormat,
    text_content: Option<&str>,
    opts: &mut TextViewOptions,
    search_open: &mut bool,
    focus_search: &mut bool,
    copied_feedback: &mut f32,
    saved_feedback: f32,
    p: &Palette,
) -> bool {
    let mut resave_clicked = false;
    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            if *search_open {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} FIND",
                            egui_phosphor::regular::MAGNIFYING_GLASS
                        ))
                        .monospace()
                        .size(11.0)
                        .color(p.accent_text)
                        .strong(),
                    );
                    let resp = styled_text_input(
                        ui,
                        &mut opts.search_query,
                        "Search text in document...",
                        280.0,
                        false,
                        p,
                    );
                    if *focus_search {
                        resp.request_focus();
                        *focus_search = false;
                    }
                    if let Some(txt) = text_content {
                        let hits = count_search_matches(txt, &opts.search_query);
                        ui.label(
                            egui::RichText::new(format!("{} MATCHES", hits))
                                .monospace()
                                .size(11.0)
                                .color(p.text_secondary),
                        );
                    }
                    if pill_button(ui, "CLEAR", false, p).clicked() {
                        opts.search_query.clear();
                    }
                    if pill_button(ui, egui_phosphor::regular::X, false, p).clicked() {
                        *search_open = false;
                        opts.search_query.clear();
                    }
                });
                ui.add_space(6.0);
            }

            ui.horizontal(|ui| {
                badge_pill(
                    ui,
                    &format!("{} LINES", format_number(meta.line_count)),
                    p,
                );
                badge_pill(ui, &meta.encoding.to_uppercase(), p);
                badge_pill(ui, &meta.line_endings, p);
                if let FileFormat::Text { kind, .. } = format {
                    badge_pill(ui, kind.short_badge(), p);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_label = if saved_feedback > 0.0 {
                        format!("{} SAVED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK)
                    };
                    if pill_button(ui, &save_label, saved_feedback > 0.0, p)
                        .on_hover_text("Re-save / Export file (Ctrl+S)")
                        .clicked()
                    {
                        resave_clicked = true;
                    }

                    let copy_label = if *copied_feedback > 0.0 {
                        format!("{} COPIED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} COPY", egui_phosphor::regular::COPY)
                    };
                    if pill_button(ui, &copy_label, *copied_feedback > 0.0, p).clicked() {
                        if let Some(txt) = text_content {
                            ui.ctx().copy_text(txt.to_string());
                            *copied_feedback = 1.6;
                        }
                    }

                    let find_label = format!("{} FIND", egui_phosphor::regular::MAGNIFYING_GLASS);
                    if pill_button(ui, &find_label, *search_open, p)
                        .on_hover_text("Search in file (Ctrl+F)")
                        .clicked()
                    {
                        *search_open = !*search_open;
                        if *search_open {
                            *focus_search = true;
                        }
                    }

                    if pill_button(ui, "A+", false, p).clicked() {
                        opts.font_size = (opts.font_size + 1.5).min(28.0);
                    }
                    if pill_button(ui, "A-", false, p).clicked() {
                        opts.font_size = (opts.font_size - 1.5).max(10.0);
                    }

                    pill_toggle(ui, "WRAP", &mut opts.wrap, p);

                    if let FileFormat::Text { kind, .. } = format {
                        if kind.has_rich_view() {
                            let label = if opts.show_raw_source {
                                format!("{} SOURCE", egui_phosphor::regular::CODE)
                            } else {
                                format!("{} RENDERED", egui_phosphor::regular::EYE)
                            };
                            if pill_button(ui, &label, !opts.show_raw_source, p)
                                .on_hover_text("Toggle between Rendered view and Raw Source")
                                .clicked()
                            {
                                opts.show_raw_source = !opts.show_raw_source;
                            }
                        }
                    }

                    let _ = Color32::TRANSPARENT;
                });
            });
        });

    resave_clicked
}

/// Bottom viewer status & controls bar for open Image files (Zoom, Rotate, Grid, 3D View, Animation, Re-Save).
pub fn render_image_bottom_bar(
    ui: &mut Ui,
    img: &LoadedImage,
    opts: &mut ImageViewOptions,
    saved_feedback: f32,
    p: &Palette,
) -> bool {
    let mut resave_clicked = false;

    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(ui, &format!("{} × {}", img.width, img.height), p);
                badge_pill(ui, img.kind.short_badge(), p);
                if opts.is_3d_view {
                    badge_pill(ui, "3D SPHERE", p);
                } else {
                    badge_pill(ui, &format!("{:.0}%", opts.zoom * 100.0), p);
                }

                // Live hover pixel inspector swatch + coordinates + hex
                if let Some((px, py, [r, g, b, a])) = opts.hover_pixel {
                    let (sw_rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(
                        sw_rect,
                        CornerRadius::same(3),
                        Color32::from_rgba_unmultiplied(r, g, b, a),
                    );
                    ui.painter().rect_stroke(
                        sw_rect,
                        CornerRadius::same(3),
                        Stroke::new(1.0, p.border_strong),
                        StrokeKind::Inside,
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{},{} #{:02X}{:02X}{:02X}",
                            px, py, r, g, b
                        ))
                        .monospace()
                        .size(10.5)
                        .color(p.text_secondary),
                    );
                }

                // Animated GIF / WebP playback controls
                if img.is_animated() {
                    ui.add_space(6.0);
                    let play_icon = if opts.playing {
                        egui_phosphor::regular::PAUSE
                    } else {
                        egui_phosphor::regular::PLAY
                    };
                    if pill_button(ui, play_icon, opts.playing, p)
                        .on_hover_text(if opts.playing { "Pause" } else { "Play" })
                        .clicked()
                    {
                        opts.playing = !opts.playing;
                    }
                    if pill_button(ui, egui_phosphor::regular::SKIP_BACK, false, p)
                        .on_hover_text("Previous frame")
                        .clicked()
                    {
                        opts.playing = false;
                        opts.current_frame = if opts.current_frame == 0 {
                            img.frames.len() - 1
                        } else {
                            opts.current_frame - 1
                        };
                        opts.texture_dirty = true;
                    }
                    if pill_button(ui, egui_phosphor::regular::SKIP_FORWARD, false, p)
                        .on_hover_text("Next frame")
                        .clicked()
                    {
                        opts.playing = false;
                        opts.current_frame = (opts.current_frame + 1) % img.frames.len();
                        opts.texture_dirty = true;
                    }
                    badge_pill(
                        ui,
                        &format!("{}/{}", opts.current_frame + 1, img.frames.len()),
                        p,
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_label = if saved_feedback > 0.0 {
                        format!("{} SAVED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK)
                    };
                    if pill_button(ui, &save_label, saved_feedback > 0.0, p)
                        .on_hover_text("Re-save / Convert image to PNG, JPG, WebP, BMP, TIFF, TGA, ICO (Ctrl+S)")
                        .clicked()
                    {
                        resave_clicked = true;
                    }

                    let view3d_label = format!("{} 3D", egui_phosphor::regular::GLOBE);
                    if pill_button(ui, &view3d_label, opts.is_3d_view, p)
                        .on_hover_text("Toggle 3D Equirectangular Sphere View")
                        .clicked()
                    {
                        opts.is_3d_view = !opts.is_3d_view;
                        if opts.is_3d_view {
                            opts.sphere_dirty = true;
                        }
                    }

                    if !opts.is_3d_view {
                        if pill_button(ui, egui_phosphor::regular::ARROW_CLOCKWISE, false, p)
                            .on_hover_text("Rotate 90° clockwise")
                            .clicked()
                        {
                            opts.rotation_steps = (opts.rotation_steps + 1) % 4;
                            opts.texture_dirty = true;
                        }

                        if img.has_alpha {
                            pill_toggle(ui, "GRID", &mut opts.checkerboard, p);
                        }

                        if pill_button(ui, "+", false, p).clicked() {
                            opts.set_zoom_target(opts.zoom_spring.target * 1.25);
                        }
                        if pill_button(ui, "-", false, p).clicked() {
                            opts.set_zoom_target(opts.zoom_spring.target / 1.25);
                        }
                        if pill_button(
                            ui,
                            "100%",
                            opts.scale_mode == ImageScaleMode::Free && (opts.zoom - 1.0).abs() < 0.02,
                            p,
                        )
                        .clicked()
                        {
                            opts.set_zoom_target(1.0);
                            opts.pan_spring.set_target(Vec2::ZERO);
                        }
                        let fill_resp = pill_button(ui, "FILL", opts.scale_mode == ImageScaleMode::Fill, p);
                        track_tooltip(&fill_resp, "FILL VIEWPORT");
                        if fill_resp.clicked() {
                            opts.set_fill();
                        }
                        let fit_resp = pill_button(ui, "FIT", opts.scale_mode == ImageScaleMode::Fit, p);
                        track_tooltip(&fit_resp, "FIT TO VIEWPORT");
                        if fit_resp.clicked() {
                            opts.set_fit();
                        }
                    }
                });
            });
        });

    resave_clicked
}


/// Bottom viewer status & controls bar for open PDF documents (Page Nav, Zoom, Themed Filter, Re-Save).
pub fn render_pdf_bottom_bar(
    ui: &mut Ui,
    doc: &LoadedPdf,
    opts: &mut PdfViewOptions,
    saved_feedback: f32,
    p: &Palette,
) -> bool {
    let mut resave_clicked = false;

    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(
                    ui,
                    &format!("PAGE {} / {}", opts.current_page + 1, doc.page_count.max(1)),
                    p,
                );
                badge_pill(ui, "PDF", p);
                badge_pill(ui, &format!("{:.0}%", opts.zoom * 100.0), p);
                if opts.filter != PdfColorFilter::Original {
                    badge_pill(ui, opts.filter.label(), p);
                }

                ui.add_space(6.0);
                if pill_button(ui, egui_phosphor::regular::CARET_LEFT, false, p)
                    .on_hover_text("Previous page (Left Arrow)")
                    .clicked()
                    && opts.current_page > 0
                {
                    opts.current_page -= 1;
                    opts.page_dirty = true;
                }
                if pill_button(ui, egui_phosphor::regular::CARET_RIGHT, false, p)
                    .on_hover_text("Next page (Right Arrow)")
                    .clicked()
                    && opts.current_page + 1 < doc.page_count
                {
                    opts.current_page += 1;
                    opts.page_dirty = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_label = if saved_feedback > 0.0 {
                        format!("{} SAVED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK)
                    };
                    if pill_button(ui, &save_label, saved_feedback > 0.0, p)
                        .on_hover_text("Export current page as PNG/JPG/WebP or save PDF copy (Ctrl+S)")
                        .clicked()
                    {
                        resave_clicked = true;
                    }

                    // Themed color filter toggle pills (DUOTONE / THEMED / ORIGINAL)
                    let duotone_lbl = format!("{} DUOTONE", egui_phosphor::regular::SWATCHES);
                    if pill_button(ui, &duotone_lbl, opts.filter == PdfColorFilter::Duotone, p)
                        .on_hover_text("Monochrome theme-accent duotone filter")
                        .clicked()
                    {
                        opts.filter = if opts.filter == PdfColorFilter::Duotone {
                            PdfColorFilter::Original
                        } else {
                            PdfColorFilter::Duotone
                        };
                        opts.filter_dirty = true;
                    }

                    let themed_lbl = format!("{} THEMED", egui_phosphor::regular::PALETTE);
                    if pill_button(ui, &themed_lbl, opts.filter == PdfColorFilter::Themed, p)
                        .on_hover_text("Recolor colorful PDFs to match your active UFO-Neo theme & accent")
                        .clicked()
                    {
                        opts.filter = if opts.filter == PdfColorFilter::Themed {
                            PdfColorFilter::Original
                        } else {
                            PdfColorFilter::Themed
                        };
                        opts.filter_dirty = true;
                    }

                    if pill_button(ui, "+", false, p).clicked() {
                        opts.set_zoom_target(opts.zoom_spring.target * 1.25);
                    }
                    if pill_button(ui, "-", false, p).clicked() {
                        opts.set_zoom_target(opts.zoom_spring.target / 1.25);
                    }
                    if pill_button(
                        ui,
                        "100%",
                        opts.scale_mode == PdfScaleMode::Free && (opts.zoom - 1.0).abs() < 0.02,
                        p,
                    )
                    .clicked()
                    {
                        opts.set_zoom_target(1.0);
                        opts.pan_spring.set_target(Vec2::ZERO);
                    }
                    let fill_resp = pill_button(ui, "FILL", opts.scale_mode == PdfScaleMode::Fill, p);
                    track_tooltip(&fill_resp, "FILL VIEWPORT");
                    if fill_resp.clicked() {
                        opts.set_fill();
                    }
                    let fit_resp = pill_button(ui, "FIT", opts.scale_mode == PdfScaleMode::Fit, p);
                    track_tooltip(&fit_resp, "FIT PAGE");
                    if fit_resp.clicked() {
                        opts.set_fit();
                    }
                });
            });
        });

    resave_clicked
}

fn truncate_path(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let tail: String = path.chars().skip(count - keep).collect();
    format!("...{}", tail)
}

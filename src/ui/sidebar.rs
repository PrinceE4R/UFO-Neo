use crate::detector::FileFormat;
use crate::spring::track_tooltip;
use crate::metadata::{format_number, FileMetadata};
use crate::theme::{
    display_font, paint_chamfered_frame, render_window_controls, Palette,
};
use crate::viewers::image_decode::{ChannelView, LoadedImage, ToneMapMode};
use crate::viewers::image_viewer::ImageViewOptions;
use crate::viewers::pdf_viewer::{LoadedPdf, PdfColorFilter, PdfViewOptions};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Margin, Pos2, Rect, ScrollArea, Sense, Stroke,
    TextureHandle, Ui, Vec2,
};
use std::path::PathBuf;

pub struct SidebarActions {
    pub open_recent: Option<PathBuf>,
}

/// Render the signature right-hand UFO-Neo Inspector panel (SYSTEM on Landing, METADATA on active file)
/// with integrated frameless window controls, 90-degree rotated display typography, technical telemetry rules,
/// PSD/ORA layer visibility toggles, and EXR/HDR 3D Environment View & tone-mapping controls.
#[allow(clippy::too_many_arguments)]
pub fn render_sidebar(
    ui: &mut Ui,
    active_meta: Option<&FileMetadata>,
    active_format: Option<&FileFormat>,
    preview_lines: Option<&[String]>,
    active_image: Option<&mut LoadedImage>,
    image_opts: Option<&mut ImageViewOptions>,
    image_thumb: Option<&TextureHandle>,
    active_pdf: Option<&LoadedPdf>,
    pdf_opts: Option<&mut PdfViewOptions>,
    pdf_thumb: Option<&TextureHandle>,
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

    // Window controls positioned in the top-right corner of the sidebar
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
            draw_heavy_rule(ui, p.sidebar_rule);
            ui.add_space(10.0);

            // Scroll wheel enabled with scrollbar completely hidden
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    if let (Some(meta), Some(fmt)) = (active_meta, active_format) {
                        if let (Some(img), Some(opts)) = (active_image, image_opts) {
                            render_image_metadata_and_controls(
                                ui,
                                meta,
                                fmt,
                                img,
                                opts,
                                image_thumb,
                                p,
                            );
                        } else if let (Some(doc), Some(popts)) = (active_pdf, pdf_opts) {
                            render_pdf_metadata_and_controls(
                                ui,
                                meta,
                                fmt,
                                doc,
                                popts,
                                pdf_thumb,
                                p,
                            );
                        } else {
                            render_metadata_fields(ui, meta, fmt, preview_lines, p);
                        }
                    } else {
                        render_system_fields(ui, recent_files, &mut actions, p);
                    }
                    ui.add_space(14.0);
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

            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            track_tooltip(
                &resp,
                if sidebar_open {
                    "COLLAPSE INSPECTOR"
                } else {
                    "EXPAND INSPECTOR"
                },
            );
            if resp.clicked() {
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
    major_block(ui, "ENGINE", "UFO NEO v0.3 // WGPU", p);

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
        ("WGPU HARDWARE RENDERER", "[GPU]"),
        ("20 TEXT & HTML FORMATS", "[P1]"),
        ("RASTER, HDR & 3D VIEW", "[P2]"),
        ("FULL PDF + THEMED FILTER", "[P3]"),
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
            egui_phosphor::regular::IMAGE,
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

#[allow(clippy::too_many_arguments)]
fn render_image_metadata_and_controls(
    ui: &mut Ui,
    meta: &FileMetadata,
    fmt: &FileFormat,
    img: &mut LoadedImage,
    opts: &mut ImageViewOptions,
    image_thumb: Option<&TextureHandle>,
    p: &Palette,
) {
    tagged_meta_row(ui, "FILE NAME", &meta.file_name.to_uppercase(), "[FN]", p);
    tagged_meta_row(ui, "FILE TYPE", &fmt.type_label(&meta.extension), "[FT]", p);

    let mp = (img.width as f64 * img.height as f64) / 1_000_000.0;
    let dim_str = format!("{} × {} PX ({:.2} MP)", img.width, img.height, mp);
    tagged_meta_row(ui, "DIMENSIONS", &dim_str, "[DIM]", p);

    let color_str = format!("{} · {}", img.color_info, img.bit_depth);
    tagged_meta_row(ui, "COLOR / DEPTH", &color_str, "[CLR]", p);

    // -----------------------------------------------------------------
    // VIEWPORT MODE (2D FLAT vs 3D SPHERE) & HDR CONTROLS (EXR / HDR)
    // -----------------------------------------------------------------
    ui.label(
        egui::RichText::new(if img.is_hdr() {
            "3D VIEW & HDR PIPELINE"
        } else {
            "VIEWPORT PROJECTION"
        })
        .size(10.0)
        .color(p.sidebar_muted)
        .strong(),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if sidebar_toggle_chip(
            ui,
            &format!("{} 2D FLAT", egui_phosphor::regular::IMAGE),
            !opts.is_3d_view,
            p,
        ) {
            opts.is_3d_view = false;
        }
        if sidebar_toggle_chip(
            ui,
            &format!("{} 3D SPHERE", egui_phosphor::regular::GLOBE),
            opts.is_3d_view,
            p,
        ) {
            opts.is_3d_view = true;
            opts.sphere_dirty = true;
        }
    });

    if opts.is_3d_view {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("FOV {:.0}°", opts.fov_deg))
                    .monospace()
                    .size(10.5)
                    .color(p.sidebar_fg)
                    .strong(),
            );
            let s = ui.add(
                egui::Slider::new(&mut opts.fov_deg, 25.0..=120.0)
                    .show_value(false),
            );
            if s.changed() {
                opts.sphere_dirty = true;
            }
            if sidebar_toggle_chip(ui, "RESET", false, p) {
                opts.yaw_spring.target = 0.0;
                opts.pitch_spring.target = 0.0;
                opts.fov_spring.target = 75.0;
                opts.fov_deg = 75.0;
                opts.sphere_dirty = true;
            }
        });
    }

    if img.is_hdr() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("EV {:+.1}", opts.exposure_ev))
                    .monospace()
                    .size(10.5)
                    .color(p.sidebar_fg)
                    .strong(),
            );
            if ui
                .add(egui::Slider::new(&mut opts.exposure_ev, -5.0..=5.0).show_value(false))
                .changed()
            {
                opts.hdr_dirty = true;
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("GAMMA {:.2}", opts.gamma))
                    .monospace()
                    .size(10.5)
                    .color(p.sidebar_fg)
                    .strong(),
            );
            if ui
                .add(egui::Slider::new(&mut opts.gamma, 0.5..=3.5).show_value(false))
                .changed()
            {
                opts.hdr_dirty = true;
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for mode in [ToneMapMode::Aces, ToneMapMode::Reinhard, ToneMapMode::Linear] {
                if sidebar_toggle_chip(ui, mode.label(), opts.tonemap == mode, p) {
                    opts.tonemap = mode;
                    opts.hdr_dirty = true;
                }
            }
        });
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for ch in [
                ChannelView::Rgb,
                ChannelView::Red,
                ChannelView::Green,
                ChannelView::Blue,
                ChannelView::Luma,
            ] {
                if sidebar_toggle_chip(ui, ch.label(), opts.channel == ch, p) {
                    opts.channel = ch;
                    opts.hdr_dirty = true;
                }
            }
        });
    }

    ui.add_space(6.0);
    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(10.0);

    // -----------------------------------------------------------------
    // INTERACTIVE LAYER VISIBILITY PANEL (PSD / ORA / KRA)
    // -----------------------------------------------------------------
    if img.has_layers() {
        let mut layers_changed = false;
        let can_toggle = img.layers.iter().any(|l| l.toggleable);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("LAYERS ({})", img.layers.len()))
                    .size(10.0)
                    .color(p.sidebar_muted)
                    .strong(),
            );
            if can_toggle {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if sidebar_toggle_chip(ui, "NONE", false, p) {
                        for l in &mut img.layers {
                            if l.toggleable {
                                l.visible = false;
                            }
                        }
                        layers_changed = true;
                    }
                    if sidebar_toggle_chip(ui, "ALL", false, p) {
                        for l in &mut img.layers {
                            if l.toggleable {
                                l.visible = true;
                            }
                        }
                        layers_changed = true;
                    }
                });
            }
        });
        ui.add_space(6.0);

        let layer_count = img.layers.len();
        for (idx, layer) in img.layers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let eye_icon = if layer.visible {
                    egui_phosphor::regular::EYE
                } else {
                    egui_phosphor::regular::EYE_SLASH
                };
                let (btn_rect, btn_resp) =
                    ui.allocate_exact_size(Vec2::new(22.0, 20.0), Sense::click());
                if layer.toggleable && btn_resp.hovered() {
                    ui.painter().rect_filled(
                        btn_rect,
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 32),
                    );
                }
                ui.painter().text(
                    btn_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    eye_icon,
                    FontId::proportional(14.0),
                    if layer.visible {
                        p.sidebar_fg
                    } else {
                        p.sidebar_muted
                    },
                );
                if layer.toggleable
                    && btn_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(if layer.visible {
                            "Hide layer"
                        } else {
                            "Show layer"
                        })
                        .clicked()
                {
                    layer.visible = !layer.visible;
                    layers_changed = true;
                }

                let name_col = if layer.visible {
                    p.sidebar_fg
                } else {
                    p.sidebar_muted
                };
                let name_text = truncate_end(&layer.name.to_uppercase(), 20);
                let name_resp = ui.add(
                    egui::Label::new(
                        egui::RichText::new(name_text)
                            .size(11.5)
                            .color(name_col)
                            .strong(),
                    )
                    .sense(Sense::click()),
                );
                if layer.toggleable
                    && name_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    layer.visible = !layer.visible;
                    layers_changed = true;
                }
            });

            if idx + 1 < layer_count {
                draw_tagged_subrule(ui, &format!("[L{:02}]", idx + 1), p);
            }
        }

        if layers_changed {
            img.recomposite_layers();
            opts.texture_dirty = true;
            opts.sphere_dirty = true;
        }

        ui.add_space(6.0);
        draw_heavy_rule(ui, p.sidebar_rule);
        ui.add_space(10.0);
    }

    // Extra technical notes (HDR dynamic range, RAW preview info, etc.)
    for (k, v) in &img.extra_notes {
        tagged_meta_row(ui, k, v, "[TX]", p);
    }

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

    // Chamfered Image Thumbnail Preview card
    if let Some(tex) = image_thumb {
        let card_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 122.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            paint_chamfered_frame(
                painter,
                rect,
                16.0,
                Color32::from_rgb(0x0B, 0x0B, 0x0B),
                Stroke::new(1.5, p.sidebar_fg),
            );
            let inner = rect.shrink(10.0);
            let tsz = tex.size_vec2();
            let scale = (inner.width() / tsz.x.max(1.0)).min((inner.height() - 16.0) / tsz.y.max(1.0));
            let draw_sz = tsz * scale;
            let img_r = Rect::from_center_size(
                Pos2::new(inner.center().x, inner.top() + (inner.height() - 16.0) * 0.5),
                draw_sz,
            );
            painter.image(
                tex.id(),
                img_r,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            painter.text(
                Pos2::new(rect.left() + 12.0, rect.bottom() - 12.0),
                egui::Align2::LEFT_CENTER,
                truncate_end(&meta.file_name.to_uppercase(), 26),
                FontId::monospace(9.0),
                Color32::WHITE,
            );
        }
    }
}


#[allow(clippy::too_many_arguments)]
fn render_pdf_metadata_and_controls(
    ui: &mut Ui,
    meta: &FileMetadata,
    fmt: &FileFormat,
    doc: &LoadedPdf,
    opts: &mut PdfViewOptions,
    pdf_thumb: Option<&TextureHandle>,
    p: &Palette,
) {
    tagged_meta_row(ui, "FILE NAME", &meta.file_name.to_uppercase(), "[FN]", p);
    tagged_meta_row(ui, "FILE TYPE", &fmt.type_label(&meta.extension), "[FT]", p);
    tagged_meta_row(
        ui,
        "PAGES",
        &format!("PAGE {} OF {}", opts.current_page + 1, doc.page_count),
        "[PG]",
        p,
    );
    let (pt_w, pt_h) = doc.current_page_pt;
    let mm_w = pt_w * 25.4 / 72.0;
    let mm_h = pt_h * 25.4 / 72.0;
    tagged_meta_row(
        ui,
        "PAGE SIZE",
        &format!("{:.0} × {:.0} PT ({:.0} × {:.0} MM)", pt_w, pt_h, mm_w, mm_h),
        "[DIM]",
        p,
    );

    // -----------------------------------------------------------------
    // PDF THEME COLOR FILTER
    // -----------------------------------------------------------------
    ui.label(
        egui::RichText::new("PDF COLOR FILTER")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for f in [
            PdfColorFilter::Original,
            PdfColorFilter::Themed,
            PdfColorFilter::Duotone,
        ] {
            if sidebar_toggle_chip(ui, f.label(), opts.filter == f, p) {
                opts.filter = f;
                opts.filter_dirty = true;
            }
        }
    });

    ui.add_space(10.0);

    // -----------------------------------------------------------------
    // PAGE NAVIGATION & QUICK JUMP
    // -----------------------------------------------------------------
    if doc.page_count > 1 {
        ui.label(
            egui::RichText::new("PAGE NAVIGATION")
                .size(10.0)
                .color(p.sidebar_muted)
                .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if sidebar_toggle_chip(ui, "FIRST", false, p) && opts.current_page != 0 {
                opts.current_page = 0;
                opts.page_dirty = true;
            }
            if sidebar_toggle_chip(ui, "PREV", false, p) && opts.current_page > 0 {
                opts.current_page -= 1;
                opts.page_dirty = true;
            }
            if sidebar_toggle_chip(ui, "NEXT", false, p)
                && opts.current_page + 1 < doc.page_count
            {
                opts.current_page += 1;
                opts.page_dirty = true;
            }
            if sidebar_toggle_chip(ui, "LAST", false, p)
                && opts.current_page != doc.page_count - 1
            {
                opts.current_page = doc.page_count - 1;
                opts.page_dirty = true;
            }
        });
        ui.add_space(6.0);
        let mut page_one_based = (opts.current_page + 1) as usize;
        if ui
            .add(
                egui::Slider::new(&mut page_one_based, 1..=doc.page_count)
                    .show_value(true),
            )
            .changed()
        {
            let target = page_one_based.saturating_sub(1);
            if target != opts.current_page {
                opts.current_page = target;
                opts.page_dirty = true;
            }
        }
        ui.add_space(10.0);
    }

    // -----------------------------------------------------------------
    // RASTERIZATION QUALITY (DPI SCALE)
    // -----------------------------------------------------------------
    ui.label(
        egui::RichText::new("RENDER QUALITY")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (lbl, sc) in [("1.5x", 1.5_f32), ("2.0x HI-DPI", 2.0_f32), ("3.0x ULTRA", 3.0_f32)] {
            if sidebar_toggle_chip(ui, lbl, (opts.render_scale - sc).abs() < 0.05, p) {
                opts.render_scale = sc;
                opts.page_dirty = true;
            }
        }
    });

    ui.add_space(6.0);
    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(10.0);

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

    // Chamfered Page Preview Card
    if let Some(tex) = pdf_thumb {
        let card_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 132.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            paint_chamfered_frame(
                painter,
                rect,
                16.0,
                Color32::from_rgb(0x0B, 0x0B, 0x0B),
                Stroke::new(1.5, p.sidebar_fg),
            );
            let inner = rect.shrink(10.0);
            let tsz = tex.size_vec2();
            let scale = (inner.width() / tsz.x.max(1.0))
                .min((inner.height() - 16.0) / tsz.y.max(1.0));
            let draw_sz = tsz * scale;
            let img_r = Rect::from_center_size(
                Pos2::new(inner.center().x, inner.top() + (inner.height() - 16.0) * 0.5),
                draw_sz,
            );
            painter.image(
                tex.id(),
                img_r,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            painter.text(
                Pos2::new(rect.left() + 12.0, rect.bottom() - 12.0),
                egui::Align2::LEFT_CENTER,
                format!("PAGE {} // {}", opts.current_page + 1, opts.filter.label()),
                FontId::monospace(9.0),
                Color32::WHITE,
            );
        }
    }
}

fn sidebar_toggle_chip(ui: &mut Ui, label: &str, active: bool, p: &Palette) -> bool {
    let (fill, fg) = if active {
        (p.sidebar_fg, p.sidebar_bg)
    } else {
        (
            Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 26),
            p.sidebar_fg,
        )
    };
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .monospace()
            .size(10.0)
            .color(fg)
            .strong(),
    )
    .fill(fill)
    .stroke(Stroke::new(1.0, p.sidebar_fg))
    .corner_radius(CornerRadius::same(6));
    ui.add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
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

/// Heavy 1.6px black section divider rule (matching reference sidebar).
fn draw_heavy_rule(ui: &mut Ui, color: Color32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 2.0), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(rect.right(), rect.center().y),
        ],
        Stroke::new(1.6, color),
    );
}

/// Thin hairline technical rule with a subtle right-aligned bracketed telemetry tag (e.g., `[01]`, `[FN]`).
fn draw_tagged_subrule(ui: &mut Ui, tag: &str, p: &Palette) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 12.0), Sense::hover());
    let tag_w = (tag.len() as f32 * 5.2 + 8.0).min(w * 0.35);
    let line_end = (rect.right() - tag_w).max(rect.left() + 8.0);
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(line_end, rect.center().y),
        ],
        Stroke::new(0.8, p.sidebar_subrule),
    );
    ui.painter().text(
        Pos2::new(rect.right(), rect.center().y),
        egui::Align2::RIGHT_CENTER,
        tag,
        FontId::monospace(8.5),
        p.sidebar_muted,
    );
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", head)
    }
}

use crate::detector::FileFormat;
use crate::spring::track_tooltip;
use crate::metadata::{format_bytes, format_number, FileMetadata};
use crate::theme::{
    display_font, paint_chamfered_frame, render_window_controls, Palette,
};
use crate::viewers::image_decode::{ChannelView, LoadedImage, ToneMapMode};
use crate::viewers::image_viewer::{Image3DShape, ImageViewOptions};
use crate::viewers::model3d_decode::LoadedModel3D;
use crate::viewers::model3d_viewer::{
    ColorOverrideMode, HdriLightPreset, Model3DViewOptions, NavPreset3D, PreviewPrimitive3D,
    ShadingMode,
};
use crate::viewers::audio_viewer::{AudioPlayer, LoopMode, VizStyle};
use crate::viewers::media_probe::format_timecode;
use crate::viewers::pdf_viewer::{LoadedPdf, PdfColorFilter, PdfViewOptions};
use crate::viewers::video_viewer::{CrtMode, VideoPlayer};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Margin, Pos2, Rect, ScrollArea, Sense, Stroke,
    TextureHandle, Ui, Vec2,
};
use std::path::PathBuf;

pub struct SidebarActions {
    pub open_recent: Option<PathBuf>,
    pub register_open_with: bool,
    pub unregister_open_with: bool,
    pub toggle_os_thumbnails_request: bool,
    pub throw_open_with: bool,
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
    sidebar_thumb: Option<&TextureHandle>,
    active_pdf: Option<&LoadedPdf>,
    pdf_opts: Option<&mut PdfViewOptions>,
    active_model3d: Option<&mut LoadedModel3D>,
    model3d_opts: Option<&mut Model3DViewOptions>,
    active_audio: Option<&mut AudioPlayer>,
    active_video: Option<&mut VideoPlayer>,
    recent_files: &[PathBuf],
    os_reg_status: Option<&str>,
    os_thumbs_enabled: bool,
    p: &Palette,
) -> SidebarActions {
    let mut actions = SidebarActions {
        open_recent: None,
        register_open_with: false,
        unregister_open_with: false,
        toggle_os_thumbnails_request: false,
        throw_open_with: false,
    };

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

    // 90-degree clockwise rotated vertical display title ("SYSTEM" / "METADATA & OPTIONS")
    let (vertical_label, rail_size) = if active_meta.is_some() {
        ("M E T A D A T A  &  O P T I O N S", 12.5)
    } else {
        ("S Y S T E M", 15.5)
    };
    let galley = ui.painter().layout_no_wrap(
        vertical_label.to_string(),
        display_font(rail_size),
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
                        // Unified Explorer-synced Thumbnail Preview Card for ALL file types (3D, CAD, ZIP, Images, PDF, Video, Audio, Code, etc.)
                        render_synced_preview_card(ui, meta, sidebar_thumb, p);
                        ui.add_space(8.0);
                        let throw_btn = ui
                            .add_sized(
                                Vec2::new(ui.available_width(), 28.0),
                                egui::Button::new(
                                    egui::RichText::new(format!(
                                        "{}  THROW / OPEN WITH APP",
                                        egui_phosphor::regular::ARROW_SQUARE_OUT
                                    ))
                                    .monospace()
                                    .size(10.5)
                                    .strong()
                                    .color(p.sidebar_fg),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.25_f32, p.sidebar_fg))
                                .corner_radius(CornerRadius::same(14)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        track_tooltip(&throw_btn, "OPEN ACTIVE FILE WITH ANOTHER OS APPLICATION");
                        if throw_btn.clicked() {
                            actions.throw_open_with = true;
                        }
                        ui.add_space(10.0);

                        if let (Some(img), Some(opts)) = (active_image, image_opts) {
                            render_image_metadata_and_controls(
                                ui,
                                meta,
                                fmt,
                                img,
                                opts,
                                &mut actions,
                                p,
                            );
                        } else if let (Some(doc), Some(popts)) = (active_pdf, pdf_opts) {
                            render_pdf_metadata_and_controls(
                                ui,
                                meta,
                                fmt,
                                doc,
                                popts,
                                p,
                            );
                        } else if let (Some(model), Some(mopts)) = (active_model3d, model3d_opts) {
                            render_model3d_metadata_and_controls(
                                ui,
                                meta,
                                fmt,
                                model,
                                mopts,
                                p,
                            );
                        } else if let Some(aud) = active_audio {
                            render_audio_metadata_and_controls(ui, meta, fmt, aud, p);
                        } else if let Some(vid) = active_video {
                            render_video_metadata_and_controls(ui, meta, fmt, vid, p);
                        } else {
                            render_metadata_fields(ui, meta, fmt, preview_lines, p);
                        }
                    } else {
                        render_system_fields(
                            ui,
                            recent_files,
                            os_reg_status,
                            os_thumbs_enabled,
                            &mut actions,
                            p,
                        );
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
        .order(egui::Order::Middle)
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
    os_reg_status: Option<&str>,
    os_thumbs_enabled: bool,
    actions: &mut SidebarActions,
    p: &Palette,
) {
    major_block(ui, "STATUS", "IDLE / READY", p);
    major_block(ui, "ENGINE", "UFO NEO v27.2 // WGPU", p);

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
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            track_tooltip(&resp, &path.display().to_string());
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
        ("VECTOR, DESIGN & ICONS", "[P4]"),
        ("3D PBR, SPLATS & OPEN WITH", "[P6]"),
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

    ui.add_space(12.0);
    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(10.0);

    // OS Integration ("Open With" registration for Windows & Linux)
    ui.label(
        egui::RichText::new("OS INTEGRATION // OPEN WITH")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let reg_btn = ui
            .add(
                egui::Button::new(
                    egui::RichText::new(format!(
                        "{} REGISTER OPEN WITH",
                        egui_phosphor::regular::APP_WINDOW
                    ))
                    .monospace()
                    .size(10.0)
                    .color(p.sidebar_bg)
                    .strong(),
                )
                .fill(p.sidebar_fg)
                .corner_radius(CornerRadius::same(12)),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        track_tooltip(
            &reg_btn,
            "ADD UFO NEO TO WINDOWS / LINUX 'OPEN WITH' MENU (NO ADMIN NEEDED)",
        );
        if reg_btn.clicked() {
            actions.register_open_with = true;
        }

        let unreg_btn = ui
            .add(
                egui::Button::new(
                    egui::RichText::new(egui_phosphor::regular::TRASH)
                        .size(12.0)
                        .color(p.sidebar_fg),
                )
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                .corner_radius(CornerRadius::same(12)),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        track_tooltip(&unreg_btn, "REMOVE UFO NEO FROM OS 'OPEN WITH' MENU");
        if unreg_btn.clicked() {
            actions.unregister_open_with = true;
        }
    });

    ui.add_space(10.0);
    // Optional OS Explorer thumbnail switch (strictly OFF by default — Open With works without it)
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("EXPLORER THUMBNAILS")
                .size(10.0)
                .color(p.sidebar_fg)
                .strong(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let sw_size = Vec2::new(42.0, 20.0);
            let (sw_rect, sw_resp) = ui.allocate_exact_size(sw_size, Sense::click());
            let sw_resp = sw_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if ui.is_rect_visible(sw_rect) {
                let painter = ui.painter();
                let r = CornerRadius::same(10);
                if os_thumbs_enabled {
                    painter.rect_filled(sw_rect, r, p.sidebar_fg);
                } else {
                    painter.rect_filled(sw_rect, r, Color32::TRANSPARENT);
                    painter.rect_stroke(
                        sw_rect,
                        r,
                        Stroke::new(1.5_f32, p.sidebar_fg),
                        egui::StrokeKind::Inside,
                    );
                }
                let knob_x = if os_thumbs_enabled {
                    sw_rect.right() - 10.0
                } else {
                    sw_rect.left() + 10.0
                };
                painter.circle_filled(
                    Pos2::new(knob_x, sw_rect.center().y),
                    6.0,
                    if os_thumbs_enabled {
                        p.sidebar_bg
                    } else {
                        p.sidebar_fg
                    },
                );
            }
            track_tooltip(
                &sw_resp,
                if os_thumbs_enabled {
                    "DISABLE OS THUMBNAIL HOOKS (RESTORES OS DEFAULT THUMBNAILS)"
                } else {
                    "OPTIONAL: ENABLE OS THUMBNAIL HOOKS (SHOWS CRITICAL WARNING FIRST)"
                },
            );
            if sw_resp.clicked() {
                actions.toggle_os_thumbnails_request = true;
            }
        });
    });
    ui.label(
        egui::RichText::new(if os_thumbs_enabled {
            "ON (OPT-IN, ISOLATED) // CLICK TO TURN OFF"
        } else {
            "OFF BY DEFAULT // OS DEFAULT THUMBNAILS"
        })
        .monospace()
        .size(9.5)
        .color(p.sidebar_muted),
    );

    if let Some(status) = os_reg_status {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(status)
                .monospace()
                .size(10.0)
                .color(p.sidebar_fg),
        );
    }

    ui.add_space(16.0);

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
            Stroke::new(1.5_f32, p.sidebar_fg),
        );
        paint_chamfered_frame(
            painter,
            rect.shrink(4.0),
            15.0,
            Color32::TRANSPARENT,
            Stroke::new(0.8_f32, p.sidebar_subrule),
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

/// Unified synced preview card rendered from the exact same `thumbnailer::render_file_thumbnail_card`
/// pipeline used by Windows & Linux Explorer thumbnails so both views match 1:1 across all file types.
fn render_synced_preview_card(
    ui: &mut Ui,
    meta: &FileMetadata,
    sidebar_thumb: Option<&TextureHandle>,
    p: &Palette,
) {
    let card_w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 148.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    paint_chamfered_frame(
        painter,
        rect,
        16.0,
        Color32::from_rgb(0x0B, 0x0B, 0x0B),
        Stroke::new(1.5_f32, p.sidebar_fg),
    );
    let inner = rect.shrink(8.0);
    let avail_h = (inner.height() - 16.0).max(24.0);
    if let Some(tex) = sidebar_thumb {
        let tsz = tex.size_vec2();
        let scale = (inner.width() / tsz.x.max(1.0)).min(avail_h / tsz.y.max(1.0));
        let draw_sz = tsz * scale;
        let img_r = Rect::from_center_size(
            Pos2::new(inner.center().x, inner.top() + avail_h * 0.5),
            draw_sz,
        );
        painter.image(
            tex.id(),
            img_r,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.text(
            Pos2::new(inner.center().x, inner.top() + avail_h * 0.5),
            egui::Align2::CENTER_CENTER,
            "SYNCING PREVIEW...",
            FontId::monospace(9.5),
            Color32::from_rgb(0x88, 0x8C, 0x96),
        );
    }
    painter.text(
        Pos2::new(rect.left() + 12.0, rect.bottom() - 12.0),
        egui::Align2::LEFT_CENTER,
        truncate_end(&meta.file_name.to_uppercase(), 26),
        FontId::monospace(9.0),
        Color32::WHITE,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_image_metadata_and_controls(
    ui: &mut Ui,
    meta: &FileMetadata,
    fmt: &FileFormat,
    img: &mut LoadedImage,
    opts: &mut ImageViewOptions,
    actions: &mut SidebarActions,
    p: &Palette,
) {
    tagged_meta_row(ui, "FILE NAME", &meta.file_name.to_uppercase(), "[FN]", p);
    tagged_meta_row(ui, "FILE TYPE", &fmt.type_label(&meta.extension), "[FT]", p);

    let mp = (img.width as f64 * img.height as f64) / 1_000_000.0;
    let dim_str = format!("{} × {} PX ({:.2} MP)", img.width, img.height, mp);
    tagged_meta_row(ui, "DIMENSIONS", &dim_str, "[DIM]", p);

    let color_str = format!("{} · {}", img.color_info, img.bit_depth);
    tagged_meta_row(ui, "COLOR / DEPTH", &color_str, "[CLR]", p);

    let (ar_w, ar_h) = simplify_ratio(img.width, img.height);
    let ar_f = img.width as f32 / img.height.max(1) as f32;
    let ar_str = format!("{}:{} ({:.2}:1)", ar_w, ar_h, ar_f);
    tagged_meta_row(ui, "ASPECT RATIO", &ar_str, "[AR]", p);

    let raw_rgba_bytes = (img.width as u64) * (img.height as u64) * 4;
    let ratio_str = if img.kind.is_vector() {
        format!("{} RAM · VECTOR", format_bytes(raw_rgba_bytes))
    } else if meta.size_bytes > 0 {
        let ratio = raw_rgba_bytes as f64 / meta.size_bytes as f64;
        format!("{} RAM ({:.1}× COMP)", format_bytes(raw_rgba_bytes), ratio)
    } else {
        format_bytes(raw_rgba_bytes)
    };
    tagged_meta_row(ui, "BUFFER / RATIO", &ratio_str, "[MEM]", p);

    let alpha_str = if img.is_animated() {
        format!(
            "{} · {} FRAMES",
            if img.has_alpha { "ALPHA" } else { "OPAQUE" },
            img.frames.len()
        )
    } else if img.has_alpha {
        "ALPHA CHANNEL PRESENT".to_string()
    } else {
        "OPAQUE (NO ALPHA)".to_string()
    };
    tagged_meta_row(ui, "TRANSPARENCY", &alpha_str, "[ALP]", p);

    if let Some((px, py, [r, g, b, a])) = opts.hover_pixel {
        let pix_str = format!("({}, {})  #{:02X}{:02X}{:02X}  A:{}", px, py, r, g, b, a);
        tagged_meta_row(ui, "HOVER PIXEL", &pix_str, "[PX]", p);
    }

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
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for sh in Image3DShape::ALL {
                if sidebar_toggle_chip(ui, sh.label(), opts.shape_3d == sh, p) {
                    opts.shape_3d = sh;
                    opts.sphere_dirty = true;
                }
            }
        });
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
        ui.add_space(6.0);
        section_label(ui, "3D NAVIGATION", p);
        ui.add_space(3.0);
        egui::ComboBox::from_id_salt("ufo_img_3d_nav_preset")
            .width((ui.available_width() - 4.0).max(160.0))
            .selected_text(opts.nav_preset.label())
            .show_ui(ui, |ui| {
                for preset in NavPreset3D::ALL {
                    ui.selectable_value(&mut opts.nav_preset, preset, preset.label());
                }
            });
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(opts.nav_preset.short_hint())
                .monospace()
                .size(9.0)
                .color(p.sidebar_muted),
        );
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
            let ev_resp = ui.add(
                egui::Slider::new(&mut opts.exposure_ev, -5.0..=5.0).show_value(false),
            );
            track_tooltip(&ev_resp, "EXPOSURE COMPENSATION (EV)");
            if ev_resp.dragged() {
                opts.hdr_dragging = true;
            }
            if ev_resp.changed() {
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
            let g_resp = ui.add(
                egui::Slider::new(&mut opts.gamma, 0.5..=3.5).show_value(false),
            );
            track_tooltip(&g_resp, "DISPLAY GAMMA CURVE");
            if g_resp.dragged() {
                opts.hdr_dragging = true;
            }
            if g_resp.changed() {
                opts.hdr_dirty = true;
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for mode in [ToneMapMode::Aces, ToneMapMode::Reinhard, ToneMapMode::Linear] {
                if sidebar_toggle_chip_tip(
                    ui,
                    mode.label(),
                    opts.tonemap == mode,
                    &format!("TONEMAP: {}", mode.label()),
                    p,
                ) {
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
                if sidebar_toggle_chip_tip(
                    ui,
                    ch.label(),
                    opts.channel == ch,
                    &format!("CHANNEL VIEW: {}", ch.label()),
                    p,
                ) {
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
    // FIGMA PROJECT & PAGE SWITCHER (PROJECTS > PAGES > LAYERS)
    // -----------------------------------------------------------------
    let mut switch_fig_page: Option<usize> = None;
    if let Some(ref fdoc) = img.figma_doc {
        ui.label(
            egui::RichText::new(format!("PROJECT // {}", fdoc.project_name.to_uppercase()))
                .size(10.0)
                .color(p.sidebar_fg)
                .strong(),
        );
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!("PAGES ({})", fdoc.pages.len()))
                .size(10.0)
                .color(p.sidebar_muted)
                .strong(),
        );
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().item_spacing.y = 4.0;
            for (pidx, pg) in fdoc.pages.iter().enumerate() {
                let lbl = truncate_end(&pg.name.to_uppercase(), 18);
                if sidebar_toggle_chip_tip(
                    ui,
                    &lbl,
                    pidx == fdoc.active_page,
                    &format!("OPEN PAGE: {}", pg.name),
                    p,
                ) {
                    switch_fig_page = Some(pidx);
                }
            }
        });
        ui.add_space(8.0);
        draw_heavy_rule(ui, p.sidebar_rule);
        ui.add_space(10.0);
    }
    if let Some(pidx) = switch_fig_page {
        img.switch_figma_page(pidx);
        opts.texture_dirty = true;
        opts.sphere_dirty = true;
        opts.springs_initialized = false;
    }

    // -----------------------------------------------------------------
    // INTERACTIVE LAYER VISIBILITY PANEL (PSD / ORA / KRA / FIGMA)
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
                let btn_resp = btn_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                if layer.toggleable {
                    track_tooltip(
                        &btn_resp,
                        if layer.visible { "HIDE LAYER" } else { "SHOW LAYER" },
                    );
                }
                if layer.toggleable && btn_resp.clicked() {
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

    tagged_meta_row(
        ui,
        "FILE SIZE",
        &format!("{} ({} B)", meta.size_human, format_number(meta.size_bytes as usize)),
        "[SZ]",
        p,
    );
    tagged_meta_row(ui, "CREATED", &meta.created, "[CR]", p);
    tagged_meta_row(ui, "MODIFIED", &meta.modified, "[TS]", p);
    tagged_meta_row(
        ui,
        "ACCESS / ENTROPY",
        &format!(
            "{} · {:.2} BITS/B",
            if meta.read_only { "READ-ONLY" } else { "READ-WRITE" },
            meta.entropy
        ),
        "[ST]",
        p,
    );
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

    if opts.folder_images.len() > 1 {
        draw_heavy_rule(ui, p.sidebar_rule);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("FOLDER MEDIA ({})", opts.folder_images.len()))
                    .size(10.0)
                    .color(p.sidebar_muted)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let s_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(egui_phosphor::regular::MAGNIFYING_GLASS)
                                .size(11.0)
                                .color(if opts.folder_search_open { p.sidebar_bg } else { p.sidebar_fg }),
                        )
                        .fill(if opts.folder_search_open { p.sidebar_fg } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                track_tooltip(&s_btn, "SEARCH FOLDER IMAGE FILES");
                if s_btn.clicked() {
                    opts.folder_search_open = !opts.folder_search_open;
                    if !opts.folder_search_open {
                        opts.folder_search_query.clear();
                    }
                }
            });
        });
        if opts.folder_search_open {
            ui.add_space(6.0);
            crate::theme::pill_search_bar(
                ui,
                &mut opts.folder_search_query,
                "Search folder images...",
                ui.available_width(),
                true,
                p,
            );
        }
        ui.add_space(6.0);
        let fq = opts.folder_search_query.trim().to_ascii_lowercase();
        for (i, img_path) in opts.folder_images.iter().enumerate() {
            let is_cur = i == opts.folder_idx;
            let raw_name = img_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("IMAGE");
            if !fq.is_empty() && !raw_name.to_ascii_lowercase().contains(&fq) {
                continue;
            }
            let name = raw_name.to_uppercase();
            let prefix = if is_cur { "▶ " } else { "   " };
            let resp = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}{}", prefix, truncate_end(&name, 24)))
                            .monospace()
                            .size(10.5)
                            .color(p.sidebar_fg)
                            .strong(),
                    )
                    .selectable(false)
                    .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            track_tooltip(&resp, raw_name);
            if resp.clicked() && !is_cur {
                actions.open_recent = Some(img_path.clone());
            }
        }
        ui.add_space(12.0);
    }
}


#[allow(clippy::too_many_arguments)]
fn render_pdf_metadata_and_controls(
    ui: &mut Ui,
    meta: &FileMetadata,
    fmt: &FileFormat,
    doc: &LoadedPdf,
    opts: &mut PdfViewOptions,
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
    let paper = detect_paper_format(mm_w, mm_h);
    tagged_meta_row(
        ui,
        "PAGE SIZE",
        &format!("{} · {:.0} × {:.0} MM ({:.1} × {:.1} IN)", paper, mm_w, mm_h, pt_w / 72.0, pt_h / 72.0),
        "[DIM]",
        p,
    );
    if doc.cached_width > 0 && doc.cached_height > 0 {
        tagged_meta_row(
            ui,
            "RENDER BUFFER",
            &format!("{} × {} PX ({:.1}× SCALE)", doc.cached_width, doc.cached_height, opts.render_scale),
            "[PX]",
            p,
        );
    }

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

    tagged_meta_row(
        ui,
        "FILE SIZE",
        &format!("{} ({} B)", meta.size_human, format_number(meta.size_bytes as usize)),
        "[SZ]",
        p,
    );
    tagged_meta_row(ui, "CREATED", &meta.created, "[CR]", p);
    tagged_meta_row(ui, "MODIFIED", &meta.modified, "[TS]", p);
    tagged_meta_row(
        ui,
        "ACCESS / ENTROPY",
        &format!(
            "{} · {:.2} BITS/B",
            if meta.read_only { "READ-ONLY" } else { "READ-WRITE" },
            meta.entropy
        ),
        "[ST]",
        p,
    );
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
    let has_icon = label.chars().any(|c| (c as u32) >= 0xE000);
    let rt = egui::RichText::new(label)
        .size(if has_icon { 11.0 } else { 10.0 })
        .color(fg)
        .strong();
    let rt = if has_icon { rt } else { rt.monospace() };
    let btn = egui::Button::new(rt)
    .fill(fill)
    .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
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
    if matches!(fmt, FileFormat::Text { .. }) {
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
        let read_mins = ((meta.word_count as f32 / 200.0).ceil() as usize).max(1);
        tagged_meta_row(
            ui,
            "WORDS / READ TIME",
            &format!("{} WORDS (~{} MIN)", format_number(meta.word_count), read_mins),
            "[WRD]",
            p,
        );
        tagged_meta_row(
            ui,
            "NON-EMPTY / MAX LINE",
            &format!("{} LINES · {} CHARS MAX", format_number(meta.non_empty_lines), meta.max_line_len),
            "[LEN]",
            p,
        );
        tagged_meta_row(ui, "INDENTATION", &meta.indent_style, "[IND]", p);
    }

    tagged_meta_row(
        ui,
        "FILE SIZE",
        &format!("{} ({} B)", meta.size_human, format_number(meta.size_bytes as usize)),
        "[SZ]",
        p,
    );
    tagged_meta_row(ui, "CREATED", &meta.created, "[CR]", p);
    tagged_meta_row(ui, "MODIFIED", &meta.modified, "[TS]", p);
    tagged_meta_row(
        ui,
        "ACCESS / ENTROPY",
        &format!(
            "{} · {:.2} BITS/B",
            if meta.read_only { "READ-ONLY" } else { "READ-WRITE" },
            meta.entropy
        ),
        "[ST]",
        p,
    );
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
            Stroke::new(1.5_f32, p.sidebar_fg),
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
        Stroke::new(1.6_f32, color),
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
        Stroke::new(0.8_f32, p.sidebar_subrule),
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

fn sidebar_toggle_chip_tip(
    ui: &mut Ui,
    label: &str,
    active: bool,
    tip: &str,
    p: &Palette,
) -> bool {
    let (fill, fg) = if active {
        (p.sidebar_fg, p.sidebar_bg)
    } else {
        (
            Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 26),
            p.sidebar_fg,
        )
    };
    let has_icon = label.chars().any(|c| (c as u32) >= 0xE000);
    let mut rt = egui::RichText::new(label).size(10.0).color(fg).strong();
    if !has_icon {
        rt = rt.monospace();
    }
    let btn = egui::Button::new(rt)
    .fill(fill)
    .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
    .corner_radius(CornerRadius::same(6));
    let resp = ui
        .add(btn)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    track_tooltip(&resp, tip);
    resp.clicked()
}

fn simplify_ratio(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (0, 0);
    }
    let mut a = w;
    let mut b = h;
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    (w / a, h / a)
}

fn detect_paper_format(mm_w: f32, mm_h: f32) -> &'static str {
    let (s, l) = if mm_w <= mm_h { (mm_w, mm_h) } else { (mm_h, mm_w) };
    if (s - 210.0).abs() < 4.0 && (l - 297.0).abs() < 4.0 {
        "A4"
    } else if (s - 215.9).abs() < 4.0 && (l - 279.4).abs() < 4.0 {
        "US LETTER"
    } else if (s - 297.0).abs() < 5.0 && (l - 420.0).abs() < 5.0 {
        "A3"
    } else if (s - 148.0).abs() < 4.0 && (l - 210.0).abs() < 4.0 {
        "A5"
    } else if (l / s.max(1.0) - 16.0 / 9.0).abs() < 0.05 {
        "16:9 SLIDE"
    } else {
        "CUSTOM"
    }
}


/// Dedicated Inspector view for 3D Models, Scenes, Animations, Skeletons & Full-Color Gaussian Splats.
#[allow(clippy::too_many_arguments)]
fn render_model3d_metadata_and_controls(
    ui: &mut Ui,
    meta: &FileMetadata,
    format: &FileFormat,
    model: &mut LoadedModel3D,
    opts: &mut Model3DViewOptions,
    p: &Palette,
) {
    // 0. Texture / Material Preview Shape (Model vs Sphere / Cube / Plane / Cylinder)
    if !model.is_gaussian_splat() {
        section_label(ui, "PREVIEW SHAPE", p);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for prim in [
                PreviewPrimitive3D::Original,
                PreviewPrimitive3D::Sphere,
                PreviewPrimitive3D::Cube,
                PreviewPrimitive3D::Plane,
                PreviewPrimitive3D::Cylinder,
            ] {
                let active = opts.preview_primitive == prim;
                let tip = match prim {
                    PreviewPrimitive3D::Original => "SHOW ORIGINAL 3D MODEL / MATERIAL",
                    PreviewPrimitive3D::Sphere => "PREVIEW MATERIAL / TEXTURE ON 3D SPHERE",
                    PreviewPrimitive3D::Cube => "PREVIEW MATERIAL / TEXTURE ON 3D CUBE",
                    PreviewPrimitive3D::Plane => "PREVIEW MATERIAL / TEXTURE ON FLAT PLANE",
                    PreviewPrimitive3D::Cylinder => "PREVIEW MATERIAL / TEXTURE ON 3D CYLINDER",
                };
                if sidebar_toggle_chip_tip(ui, prim.label(), active, tip, p) {
                    opts.preview_primitive = prim;
                    opts.dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        });
        draw_tagged_rule(ui, "PRV", p);

        // 0a. HDRI Environment Lighting (brightens dark & metallic models with procedural IBL)
        section_label(ui, "HDRI LIGHTING", p);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for preset in [
                HdriLightPreset::Off,
                HdriLightPreset::Studio,
                HdriLightPreset::Daylight,
                HdriLightPreset::Sunset,
                HdriLightPreset::Neon,
            ] {
                let active = opts.hdri_preset == preset;
                let tip = match preset {
                    HdriLightPreset::Off => "DISABLE HDRI IBL (DIRECT 3-POINT LIGHTS ONLY)",
                    HdriLightPreset::Studio => "NEUTRAL STUDIO SOFTBOX HDRI LIGHTING",
                    HdriLightPreset::Daylight => "BRIGHT OUTDOOR SKY & SUN HDRI LIGHTING",
                    HdriLightPreset::Sunset => "WARM GOLDEN HORIZON SUNSET HDRI LIGHTING",
                    HdriLightPreset::Neon => "CYBER DUAL-RIM NEON STUDIO HDRI LIGHTING",
                };
                if sidebar_toggle_chip_tip(ui, preset.label(), active, tip, p) {
                    opts.hdri_preset = preset;
                    opts.dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        });
        if opts.hdri_preset != HdriLightPreset::Off {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("INTENSITY")
                        .monospace()
                        .size(9.5)
                        .color(p.sidebar_fg),
                );
                let sl = ui.add(
                    egui::Slider::new(&mut opts.hdri_intensity, 0.2..=3.0)
                        .step_by(0.05)
                        .show_value(true),
                );
                if sl.changed() {
                    opts.dirty = true;
                    ui.ctx().request_repaint();
                }
            });
        }
        draw_tagged_rule(ui, "IBL", p);
    }

    // 0b. STEP-to-Mesh Algorithm Switcher (Surface Based vs Model Based)
    if model.kind == crate::detector::Model3DKind::Step {
        section_label(ui, "STEP TO MESH", p);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            let is_surf = opts.step_algo == crate::viewers::model3d_viewer::StepMeshAlgorithm::SurfaceBased;
            if sidebar_toggle_chip_tip(
                ui,
                "SURFACE BASED",
                is_surf,
                "Renders each CAD surface individually as high-res trimmed NURBS with crisp seam edges (color & transparency supported)",
                p,
            ) && !is_surf
            {
                opts.step_redecode_requested =
                    Some(crate::viewers::model3d_viewer::StepMeshAlgorithm::SurfaceBased);
                ui.ctx().request_repaint();
            }
            let is_mod = opts.step_algo == crate::viewers::model3d_viewer::StepMeshAlgorithm::ModelBased;
            if sidebar_toggle_chip_tip(
                ui,
                "MODEL BASED",
                is_mod,
                "Welds faces into a closed, watertight triangular solid mesh for fast viewing (color & transparency supported)",
                p,
            ) && !is_mod
            {
                opts.step_redecode_requested =
                    Some(crate::viewers::model3d_viewer::StepMeshAlgorithm::ModelBased);
                ui.ctx().request_repaint();
            }
        });
        draw_tagged_rule(ui, "CAD", p);
    }

    // 1. 3D Shading & Render Modes
    section_label(ui, "3D SHADING MODE", p);
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for mode in ShadingMode::ALL {
            let active = opts.shading == mode;
            let tip = match mode {
                ShadingMode::Textured => "LIT TEXTURED / VERTEX COLOR SHADING",
                ShadingMode::Solid => "STUDIO CLAY SOLID SHADING",
                ShadingMode::Zebra => "CAD CLASS-A ZEBRA CURVATURE & CONTINUITY ANALYZER",
                ShadingMode::Wireframe => "WIREFRAME EDGE VIEW",
                ShadingMode::XRay => "TRANSLUCENT X-RAY FRESNEL VIEW",
                ShadingMode::Points => "VERTEX / SPLAT POINT CLOUD",
                ShadingMode::SkeletonOnly => "SHOW SKELETON & BONES ONLY",
            };
            if sidebar_toggle_chip_tip(ui, mode.label(), active, tip, p) {
                opts.shading = mode;
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        }
    });
    ui.add_space(6.0);

    // 1b. Color Override (Default / Theme / Custom / Random + Themed Palette & Zebra)
    section_label(ui, "OBJECT COLOR & ZEBRA STYLE", p);
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        for cmode in ColorOverrideMode::ALL {
            let active = opts.color_override == cmode;
            let tip = match cmode {
                ColorOverrideMode::Default => "USE ORIGINAL MATERIAL / DEFAULT WHITE COLOR",
                ColorOverrideMode::Theme => "OVERRIDE OBJECT WITH ACTIVE THEME ACCENT COLOR",
                ColorOverrideMode::Custom => "OVERRIDE OBJECT WITH CUSTOM PICKED COLOR",
                ColorOverrideMode::Random => "RANDOM COLORS PER CAD SURFACE (SURFACE VIEW), WHOLE OBJECT (MODEL VIEW), OR DISCONNECTED MESH (GLB/OBJ/FBX) · CLICK AGAIN TO RE-ROLL",
            };
            if sidebar_toggle_chip_tip(ui, cmode.label(), active, tip, p) {
                if cmode == ColorOverrideMode::Random && opts.color_override == ColorOverrideMode::Random {
                    opts.random_seed = opts.random_seed.wrapping_add(1);
                } else {
                    opts.color_override = cmode;
                }
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        }
        if sidebar_toggle_chip_tip(
            ui,
            if opts.themed_color_mode { "THEMED: ON" } else { "THEMED: OFF" },
            opts.themed_color_mode,
            "USE THEME COLOR SHADES FOR RANDOM COLORS & THEMED ZEBRA STRIPES",
            p,
        ) {
            opts.themed_color_mode = !opts.themed_color_mode;
            opts.dirty = true;
            ui.ctx().request_repaint();
        }
    });
    if opts.color_override == ColorOverrideMode::Custom {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("CUSTOM COLOR")
                    .monospace()
                    .size(10.0)
                    .color(p.sidebar_fg),
            );
            if ui.color_edit_button_srgb(&mut opts.custom_color).changed() {
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        });
    }
    ui.add_space(6.0);

    // 1c. 3D Navigation Presets (Blender, Godot Orbit/Fly, Maya, C4D, CAD, Touchpad)
    section_label(ui, "3D NAVIGATION", p);
    ui.add_space(4.0);
    egui::ComboBox::from_id_salt("ufo_model3d_nav_preset")
        .width((ui.available_width() - 4.0).max(160.0))
        .selected_text(opts.nav_preset.label())
        .show_ui(ui, |ui| {
            for preset in NavPreset3D::ALL {
                if ui.selectable_value(&mut opts.nav_preset, preset, preset.label()).changed() {
                    opts.dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        });
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(opts.nav_preset.short_hint())
            .monospace()
            .size(9.0)
            .color(p.sidebar_muted),
    );
    ui.add_space(6.0);

    // Unified Skeleton Overlay toggle (view skeleton along with mesh!)
    if !model.nodes.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            if sidebar_toggle_chip_tip(
                ui,
                if opts.show_skeleton { "SKELETON OVERLAY: ON" } else { "SKELETON OVERLAY: OFF" },
                opts.show_skeleton,
                "VIEW 3D SKELETON & BONES OVERLAID ON THE MESH",
                p,
            ) {
                opts.show_skeleton = !opts.show_skeleton;
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        });
        ui.add_space(4.0);
    }

    // Per-part visibility toggles when a 3D model has multiple sub-meshes
    if model.meshes.len() > 1 {
        ui.collapsing(
            egui::RichText::new(format!("SCENE PARTS ({})", model.meshes.len()))
                .font(FontId::new(10.0, egui::FontFamily::Proportional))
                .color(p.text_muted),
            |ui| {
                if !opts.hidden_meshes.is_empty() {
                    if sidebar_toggle_chip_tip(ui, "SHOW ALL PARTS", false, "REVEAL ALL HIDDEN MESH PARTS", p) {
                        opts.hidden_meshes.clear();
                        opts.dirty = true;
                        ui.ctx().request_repaint();
                    }
                    ui.add_space(3.0);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (mi, sm) in model.meshes.iter().enumerate().take(48) {
                        let visible = !opts.hidden_meshes.contains(&mi);
                        let short = if sm.name.len() > 16 {
                            format!("{}…", &sm.name[..15])
                        } else {
                            sm.name.clone()
                        };
                        let lbl = format!(
                            "{} {}",
                            if visible { egui_phosphor::regular::EYE } else { egui_phosphor::regular::EYE_SLASH },
                            short.to_uppercase()
                        );
                        if sidebar_toggle_chip_tip(ui, &lbl, visible, &sm.name, p) {
                            if visible {
                                opts.hidden_meshes.insert(mi);
                            } else {
                                opts.hidden_meshes.remove(&mi);
                            }
                            opts.dirty = true;
                            ui.ctx().request_repaint();
                        }
                    }
                });
            },
        );
        ui.add_space(4.0);
    }

    // Projection & Ortho Rotate Controls
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        if sidebar_toggle_chip_tip(
            ui,
            if opts.orthographic { "ORTHOGRAPHIC" } else { "PERSPECTIVE" },
            opts.orthographic,
            "TOGGLE ORTHOGRAPHIC / PERSPECTIVE CAMERA",
            p,
        ) {
            opts.orthographic = !opts.orthographic;
            opts.dirty = true;
            ui.ctx().request_repaint();
        }
        if sidebar_toggle_chip_tip(
            ui,
            &format!("{} -90°", egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE),
            false,
            "ROTATE VIEW ANTICLOCKWISE 90°",
            p,
        ) {
            opts.rotate_roll_90(false);
            ui.ctx().request_repaint();
        }
        if sidebar_toggle_chip_tip(
            ui,
            &format!("{} +90°", egui_phosphor::regular::ARROW_CLOCKWISE),
            false,
            "ROTATE VIEW CLOCKWISE 90°",
            p,
        ) {
            opts.rotate_roll_90(true);
            ui.ctx().request_repaint();
        }
    });

    // Anti-Aliasing (2x SSAA) & Auto Angle-Based Smoothing Controls
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
        if sidebar_toggle_chip_tip(
            ui,
            if opts.anti_aliasing { "AA MSAA 4×: ON" } else { "AA MSAA 4×: OFF" },
            opts.anti_aliasing,
            "TOGGLE HARDWARE 4× MSAA / REAL-TIME FXAA",
            p,
        ) {
            opts.anti_aliasing = !opts.anti_aliasing;
            opts.dirty = true;
            ui.ctx().request_repaint();
        }
        if !model.meshes.is_empty() {
            if sidebar_toggle_chip_tip(
                ui,
                if opts.auto_smooth { "AUTO-SMOOTH: ON" } else { "AUTO-SMOOTH: OFF" },
                opts.auto_smooth,
                "TOGGLE ANGLE-BASED CREASE SMOOTHING",
                p,
            ) {
                opts.auto_smooth = !opts.auto_smooth;
                if opts.auto_smooth {
                    model.apply_auto_smooth(opts.auto_smooth_angle);
                } else {
                    model.clear_auto_smooth();
                }
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        }
    });
    if opts.auto_smooth && !model.meshes.is_empty() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("SMOOTH ANGLE  {:.0}°", opts.auto_smooth_angle))
                    .monospace()
                    .size(9.5)
                    .color(p.sidebar_fg)
                    .strong(),
            );
        });
        let ang_resp = ui.add(
            egui::Slider::new(&mut opts.auto_smooth_angle, 0.0..=180.0)
                .show_value(false)
                .step_by(1.0),
        );
        track_tooltip(&ang_resp, "CREASE ANGLE THRESHOLD FOR AUTO-SMOOTH NORMALS");
        if ang_resp.changed() {
            model.apply_auto_smooth(opts.auto_smooth_angle);
            opts.dirty = true;
            ui.ctx().request_repaint();
        }
    }

    if model.is_gaussian_splat() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("SPLAT SIZE  {:.2}×", opts.splat_size_scale))
                    .monospace()
                    .size(9.5)
                    .color(p.sidebar_fg)
                    .strong(),
            );
        });
        let resp = ui.add(
            egui::Slider::new(&mut opts.splat_size_scale, 0.35..=2.5)
                .show_value(false)
                .step_by(0.05),
        );
        track_tooltip(&resp, "ADJUST GAUSSIAN SPLAT RADIUS");
        if resp.changed() {
            opts.dirty = true;
            ui.ctx().request_repaint();
        }
    }

    draw_tagged_rule(ui, "3D", p);

    // 2. Embedded Animations (play one at a time + Skeleton Only quick toggle)
    if !model.animations.is_empty() {
        section_label(
            ui,
            &format!("EMBEDDED ANIMATIONS ({})", model.animations.len()),
            p,
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            let play_lbl = if opts.anim_playing {
                format!("{} PAUSE", egui_phosphor::regular::PAUSE)
            } else {
                format!("{} PLAY", egui_phosphor::regular::PLAY)
            };
            if sidebar_toggle_chip_tip(ui, &play_lbl, opts.anim_playing, "PLAY OR PAUSE ANIMATION", p) {
                opts.anim_playing = !opts.anim_playing;
                ui.ctx().request_repaint();
            }
            if sidebar_toggle_chip_tip(ui, "LOOP", opts.anim_loop, "LOOP ACTIVE ANIMATION", p) {
                opts.anim_loop = !opts.anim_loop;
            }
            let skel_active = opts.shading == ShadingMode::SkeletonOnly;
            if sidebar_toggle_chip_tip(
                ui,
                "SKELETON ONLY",
                skel_active,
                "HIDE MESH AND SHOW ANIMATED BONES ONLY",
                p,
            ) {
                opts.shading = if skel_active {
                    ShadingMode::Textured
                } else {
                    ShadingMode::SkeletonOnly
                };
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        });

        // Timeline scrubber for active clip
        if let Some(aidx) = opts.active_anim {
            if let Some(clip) = model.animations.get(aidx) {
                let dur = clip.duration.max(0.01);
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("TIME  {:.2}s / {:.2}s", opts.anim_time, dur))
                        .monospace()
                        .size(9.5)
                        .color(p.sidebar_fg),
                );
                let scrub = ui.add(
                    egui::Slider::new(&mut opts.anim_time, 0.0..=dur)
                        .show_value(false),
                );
                track_tooltip(&scrub, "SCRUB ANIMATION TIMELINE");
                if scrub.changed() {
                    opts.dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        }

        // Speed presets
        ui.horizontal(|ui| {
            for spd in [0.25f32, 0.5, 1.0, 2.0] {
                let active = (opts.anim_speed - spd).abs() < 0.01;
                if sidebar_toggle_chip_tip(
                    ui,
                    &format!("{}×", spd),
                    active,
                    "ANIMATION PLAYBACK SPEED",
                    p,
                ) {
                    opts.anim_speed = spd;
                }
            }
        });

        ui.add_space(4.0);
        // Clip selector list (one animation at a time)
        for (ai, clip) in model.animations.iter().enumerate() {
            let selected = opts.active_anim == Some(ai);
            let lbl = format!("{}  ({:.1}s)", clip.name.to_uppercase(), clip.duration);
            if sidebar_toggle_chip_tip(
                ui,
                &lbl,
                selected,
                "PLAY THIS ANIMATION CLIP",
                p,
            ) {
                opts.active_anim = Some(ai);
                opts.anim_time = 0.0;
                opts.anim_playing = true;
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
            ui.add_space(3.0);
        }
        draw_tagged_rule(ui, "ANM", p);
    }

    // 3. Loaded & Auto-Detected Nearby Folder Textures
    if !model.textures.is_empty() || !model.nearby_textures.is_empty() {
        section_label(
            ui,
            &format!(
                "TEXTURES ({} LOADED · {} NEARBY)",
                model.textures.len(),
                model.nearby_textures.len()
            ),
            p,
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            if sidebar_toggle_chip_tip(
                ui,
                "DEFAULT",
                opts.override_tex.is_none(),
                "USE MODEL'S DEFAULT MATERIAL TEXTURES",
                p,
            ) {
                opts.override_tex = None;
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
            for (ti, tex) in model.textures.iter().enumerate() {
                let active = opts.override_tex == Some(ti);
                let short = if tex.name.len() > 16 {
                    format!("{}…", &tex.name[..15])
                } else {
                    tex.name.clone()
                };
                if sidebar_toggle_chip_tip(
                    ui,
                    &short.to_uppercase(),
                    active,
                    &format!("APPLY TEXTURE {} ({}×{})", tex.name, tex.width, tex.height),
                    p,
                ) {
                    opts.override_tex = Some(ti);
                    opts.shading = ShadingMode::Textured;
                    opts.dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        });

        if !model.nearby_textures.is_empty() {
            ui.add_space(4.0);
            let mut apply_path: Option<PathBuf> = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for tp in model.nearby_textures.iter().take(12) {
                    let fname = tp
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("tex");
                    let short = if fname.len() > 15 {
                        format!("{}…", &fname[..14])
                    } else {
                        fname.to_string()
                    };
                    if sidebar_toggle_chip_tip(
                        ui,
                        &format!("+ {}", short.to_uppercase()),
                        false,
                        &format!("LOAD & APPLY NEARBY TEXTURE: {}", tp.display()),
                        p,
                    ) {
                        apply_path = Some(tp.clone());
                    }
                }
            });
            if let Some(tp) = apply_path {
                if let Some(tid) = model.load_external_texture(&tp) {
                    opts.override_tex = Some(tid);
                    opts.shading = ShadingMode::Textured;
                    opts.dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        }
        draw_tagged_rule(ui, "TEX", p);
    }

    // 4. Rich 3D Technical Telemetry
    meta_field(ui, "FILE NAME", &meta.file_name.to_uppercase(), "FN", p);
    meta_field(ui, "FILE TYPE", &format.type_label(&meta.extension), "FT", p);

    if model.is_gaussian_splat() {
        meta_two_col(
            ui,
            "GAUSSIAN SPLATS",
            &format_number(model.splats.len()),
            "COLOR SPACE",
            "FULL RGB (SH-DC)",
            "GS",
            p,
        );
    } else {
        meta_two_col(
            ui,
            "VERTICES",
            &format_number(model.total_vertices()),
            "TRIANGLES",
            &format_number(model.total_triangles()),
            "GEO",
            p,
        );
        meta_two_col(
            ui,
            "SUB-MESHES",
            &model.meshes.len().to_string(),
            "MATERIALS",
            &model.materials.len().to_string(),
            "MAT",
            p,
        );
    }

    if model.has_skeleton() || !model.animations.is_empty() {
        meta_two_col(
            ui,
            "BONES / NODES",
            &model.bone_count().to_string(),
            "ANIM CLIPS",
            &model.animations.len().to_string(),
            "RIG",
            p,
        );
    }

    let dx = (model.bounds_max[0] - model.bounds_min[0]).abs();
    let dy = (model.bounds_max[1] - model.bounds_min[1]).abs();
    let dz = (model.bounds_max[2] - model.bounds_min[2]).abs();
    meta_field(
        ui,
        "BOUNDING BOX (W × H × D)",
        &format!("{:.2} × {:.2} × {:.2}", dx, dy, dz),
        "BOX",
        p,
    );

    for (k, v) in &model.extra_notes {
        meta_field(ui, k, v, "3D", p);
    }

    meta_two_col(
        ui,
        "FILE SIZE",
        &meta.size_human,
        "EXACT BYTES",
        &format_number(meta.size_bytes as usize),
        "SZ",
        p,
    );
    meta_two_col(
        ui,
        "MODIFIED",
        &meta.modified,
        "ENTROPY",
        &format!("{:.2} b/B", meta.entropy),
        "TM",
        p,
    );
    meta_field(ui, "DIRECTORY", &meta.directory, "DIR", p);
    meta_hash(ui, "SHA-256", &meta.sha256, p);
}

fn render_audio_metadata_and_controls(
    ui: &mut Ui,
    meta: &FileMetadata,
    fmt: &FileFormat,
    player: &mut AudioPlayer,
    p: &Palette,
) {
    tagged_meta_row(ui, "FILE NAME", &meta.file_name.to_uppercase(), "[FN]", p);
    tagged_meta_row(ui, "FORMAT", &fmt.type_label(&meta.extension), "[FT]", p);
    if let Some(ref title) = player.info.title {
        tagged_meta_row(ui, "TITLE", &title.to_uppercase(), "[ID3]", p);
    }
    if let Some(ref artist) = player.info.artist {
        tagged_meta_row(ui, "ARTIST", &artist.to_uppercase(), "[ART]", p);
    }
    if let Some(ref album) = player.info.album {
        tagged_meta_row(ui, "ALBUM", &album.to_uppercase(), "[ALB]", p);
    }
    let dur_str = format_timecode(player.info.duration_secs);
    let codec_str = format!(
        "{} · {} KBPS",
        player.info.audio_codec.as_deref().unwrap_or("PCM"),
        player.info.bitrate_kbps
    );
    tagged_meta_row(ui, "DURATION", &dur_str, "[DUR]", p);
    tagged_meta_row(ui, "CODEC / BITRATE", &codec_str, "[AUD]", p);
    let sr_str = format!(
        "{} HZ · {} CH · {}",
        player.info.sample_rate.max(44100),
        player.info.channels.max(2),
        player.backend_label
    );
    tagged_meta_row(ui, "STREAM", &sr_str, "[DSP]", p);
    tagged_meta_row(ui, "FILE SIZE", &meta.size_human, "[SZ]", p);

    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(10.0);

    ui.label(
        egui::RichText::new("VISUALIZER & PLAYBACK")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for style in VizStyle::ALL {
            let active = player.viz_style == style;
            let btn = ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(style.label())
                            .monospace()
                            .size(9.5)
                            .strong()
                            .color(if active { p.sidebar_bg } else { p.sidebar_fg }),
                    )
                    .fill(if active { p.sidebar_fg } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                    .corner_radius(CornerRadius::same(10)),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if btn.clicked() {
                player.viz_style = style;
            }
        }
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for lm in [LoopMode::Off, LoopMode::All, LoopMode::One] {
            let active = player.loop_mode == lm;
            let btn = ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(lm.label())
                            .monospace()
                            .size(9.5)
                            .strong()
                            .color(if active { p.sidebar_bg } else { p.sidebar_fg }),
                    )
                    .fill(if active { p.sidebar_fg } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                    .corner_radius(CornerRadius::same(10)),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if btn.clicked() {
                player.loop_mode = lm;
                player.loop_mode.save();
            }
        }
    });

    if player.playlist.len() > 1 {
        ui.add_space(12.0);
        draw_heavy_rule(ui, p.sidebar_rule);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("FOLDER MEDIA ({})", player.playlist.len()))
                    .size(10.0)
                    .color(p.sidebar_muted)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let s_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(egui_phosphor::regular::MAGNIFYING_GLASS)
                                .size(11.0)
                                .color(if player.folder_search_open { p.sidebar_bg } else { p.sidebar_fg }),
                        )
                        .fill(if player.folder_search_open { p.sidebar_fg } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                track_tooltip(&s_btn, "SEARCH FOLDER AUDIO FILES");
                if s_btn.clicked() {
                    player.folder_search_open = !player.folder_search_open;
                    if !player.folder_search_open {
                        player.folder_search_query.clear();
                    }
                }
            });
        });
        if player.folder_search_open {
            ui.add_space(6.0);
            crate::theme::pill_search_bar(
                ui,
                &mut player.folder_search_query,
                "Search folder media...",
                ui.available_width(),
                true,
                p,
            );
        }
        ui.add_space(6.0);
        let fq = player.folder_search_query.trim().to_ascii_lowercase();
        let mut switch_to: Option<PathBuf> = None;
        for (i, track_path) in player.playlist.iter().enumerate() {
            let is_cur = i == player.playlist_idx;
            let raw_name = track_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("TRACK");
            if !fq.is_empty() && !raw_name.to_ascii_lowercase().contains(&fq) {
                continue;
            }
            let name = raw_name.to_uppercase();
            let prefix = if is_cur { "▶ " } else { "   " };
            let resp = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}{}", prefix, truncate_end(&name, 24)))
                            .monospace()
                            .size(10.5)
                            .color(p.sidebar_fg)
                            .strong(),
                    )
                    .selectable(false)
                    .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() && !is_cur {
                switch_to = Some(track_path.clone());
            }
        }
        if let Some(p_next) = switch_to {
            player.load_track(&p_next);
        }
    }
}

fn render_video_metadata_and_controls(
    ui: &mut Ui,
    meta: &FileMetadata,
    fmt: &FileFormat,
    player: &mut VideoPlayer,
    p: &Palette,
) {
    tagged_meta_row(ui, "FILE NAME", &meta.file_name.to_uppercase(), "[FN]", p);
    tagged_meta_row(ui, "FORMAT", &fmt.type_label(&meta.extension), "[FT]", p);
    let res_str = format!(
        "{} × {} @ {:.2} FPS",
        player.info.width, player.info.height, player.info.fps
    );
    tagged_meta_row(ui, "RESOLUTION", &res_str, "[VID]", p);
    let codec_str = format!(
        "{} / {}",
        player.info.video_codec.as_deref().unwrap_or("VIDEO"),
        player.info.audio_codec.as_deref().unwrap_or("NO AUDIO")
    );
    tagged_meta_row(ui, "CODECS", &codec_str, "[ENC]", p);
    tagged_meta_row(
        ui,
        "DURATION",
        &format_timecode(player.info.duration_secs),
        "[DUR]",
        p,
    );
    tagged_meta_row(ui, "FILE SIZE", &meta.size_human, "[SZ]", p);

    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(10.0);

    // Video Loop Mode (persisted across sessions; defaults to Loop One)
    ui.label(
        egui::RichText::new("LOOP MODE")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for lm in [LoopMode::Off, LoopMode::All, LoopMode::One] {
            let active = player.loop_mode == lm;
            let btn = ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(lm.label())
                            .monospace()
                            .size(9.5)
                            .strong()
                            .color(if active { p.sidebar_bg } else { p.sidebar_fg }),
                    )
                    .fill(if active { p.sidebar_fg } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                    .corner_radius(CornerRadius::same(10)),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if btn.clicked() {
                player.loop_mode = lm;
                player.loop_mode.save();
            }
        }
    });
    ui.add_space(10.0);

    // Themed Alien CRT & CCTV Surveillance Filter Controls!
    ui.label(
        egui::RichText::new("CRT / CCTV TERMINAL FILTER")
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for mode in [CrtMode::Off, CrtMode::ThemedCrt, CrtMode::PhosphorColor, CrtMode::Cctv] {
            let active = player.crt.mode == mode;
            let btn = ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(mode.label())
                            .monospace()
                            .size(9.5)
                            .strong()
                            .color(if active { p.sidebar_bg } else { p.sidebar_fg }),
                    )
                    .fill(if active { p.sidebar_fg } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                    .corner_radius(CornerRadius::same(10)),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if btn.clicked() {
                player.crt.mode = mode;
            }
        }
    });

    if player.crt.mode != CrtMode::Off {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            if sidebar_toggle_chip_tip(
                ui,
                if player.crt.animated_scanlines {
                    "ANIM SCANLINES: ON"
                } else {
                    "ANIM SCANLINES: OFF"
                },
                player.crt.animated_scanlines,
                "TOGGLE ROLLING ANIMATED CRT SCANLINES",
                p,
            ) {
                player.crt.animated_scanlines = !player.crt.animated_scanlines;
            }
            if sidebar_toggle_chip_tip(
                ui,
                if player.crt.edge_glow {
                    "EDGE GLOW: ON"
                } else {
                    "EDGE GLOW: OFF"
                },
                player.crt.edge_glow,
                "TOGGLE OUTER CRT SCREEN DROP-SHADOW EDGE GLOW (OFF BY DEFAULT)",
                p,
            ) {
                player.crt.edge_glow = !player.crt.edge_glow;
            }
            if sidebar_toggle_chip_tip(
                ui,
                &format!("{} RESET", egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE),
                false,
                "RESET ALL CRT SLIDERS TO DEFAULT",
                p,
            ) {
                player.crt.reset_sliders();
            }
        });
        ui.add_space(8.0);
        ui.label(egui::RichText::new("FISHEYE CURVATURE").monospace().size(9.5).color(p.sidebar_fg));
        ui.add(egui::Slider::new(&mut player.crt.curvature, 0.0..=0.45).show_value(true));

        ui.label(egui::RichText::new("THEMED PHOSPHOR BLOOM").monospace().size(9.5).color(p.sidebar_fg));
        ui.add(egui::Slider::new(&mut player.crt.bloom, 0.0..=1.5).show_value(true));

        ui.label(egui::RichText::new("CRT SCANLINES").monospace().size(9.5).color(p.sidebar_fg));
        ui.add(egui::Slider::new(&mut player.crt.scanlines, 0.0..=1.0).show_value(true));

        ui.label(egui::RichText::new("EDGE CHROMA / GLITCH").monospace().size(9.5).color(p.sidebar_fg));
        ui.add(egui::Slider::new(&mut player.crt.chroma, 0.0..=1.0).show_value(true));

        ui.label(egui::RichText::new("TUBE VIGNETTE").monospace().size(9.5).color(p.sidebar_fg));
        ui.add(egui::Slider::new(&mut player.crt.vignette, 0.0..=1.0).show_value(true));
    }

    // Full Audio track selector (shows all embedded streams with language, codec, channels & title)
    if !player.info.audio_tracks.is_empty() {
        ui.add_space(10.0);
        draw_heavy_rule(ui, p.sidebar_rule);
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!("AUDIO TRACKS ({})", player.info.audio_tracks.len()))
                .size(10.0)
                .color(p.sidebar_muted)
                .strong(),
        );
        ui.add_space(4.0);
        let mut pick_audio = None;
        for tr in &player.info.audio_tracks {
            let active = tr.audio_ord == player.active_audio_track;
            let lbl = if tr.title.is_empty() {
                format!(
                    "#{} {} · {} · {}CH · {}KHZ",
                    tr.audio_ord + 1,
                    tr.language,
                    tr.codec,
                    tr.channels,
                    tr.sample_rate / 1000
                )
            } else {
                format!(
                    "#{} {} · {} ({}CH)",
                    tr.audio_ord + 1,
                    tr.language,
                    truncate_end(&tr.title, 16),
                    tr.channels
                )
            };
            let btn = ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(lbl)
                            .monospace()
                            .size(9.5)
                            .color(if active { p.sidebar_bg } else { p.sidebar_fg }),
                    )
                    .fill(if active { p.sidebar_fg } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                    .corner_radius(CornerRadius::same(8)),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if btn.clicked() && !active {
                pick_audio = Some(tr.audio_ord);
            }
        }
        if let Some(ord) = pick_audio {
            player.switch_audio_track(ord);
        }
    }

    // Full Subtitle track selector (OFF + all embedded tracks + Load External .SRT/.VTT/.ASS)
    ui.add_space(10.0);
    draw_heavy_rule(ui, p.sidebar_rule);
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(format!("SUBTITLES ({})", player.info.subtitle_tracks.len()))
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
    ui.add_space(4.0);
    let mut pick_sub: Option<Option<usize>> = None;
    let off_active = !player.subtitles_enabled;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(
                egui::Button::new(
                    egui::RichText::new("OFF")
                        .monospace()
                        .size(9.5)
                        .color(if off_active { p.sidebar_bg } else { p.sidebar_fg }),
                )
                .fill(if off_active { p.sidebar_fg } else { Color32::TRANSPARENT })
                .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                .corner_radius(CornerRadius::same(8)),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            pick_sub = Some(None);
        }
        if ui
            .add(
                egui::Button::new(
                    egui::RichText::new("+ LOAD .SRT/.VTT/.ASS")
                        .monospace()
                        .size(9.5)
                        .color(p.sidebar_fg),
                )
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                .corner_radius(CornerRadius::same(8)),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            if let Some(sub_file) = rfd::FileDialog::new()
                .add_filter("Subtitles", &["srt", "vtt", "ass", "ssa"])
                .pick_file()
            {
                player.load_external_subtitle_file(&sub_file);
            }
        }
    });
    if let Some(ref ext_name) = player.external_sub_name {
        ui.add_space(4.0);
        let active = player.subtitles_enabled && player.active_sub_track.is_none();
        ui.add(
            egui::Button::new(
                egui::RichText::new(format!("EXT · {}", truncate_end(ext_name, 20)))
                    .monospace()
                    .size(9.5)
                    .color(if active { p.sidebar_bg } else { p.sidebar_fg }),
            )
            .fill(if active { p.sidebar_fg } else { Color32::TRANSPARENT })
            .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
            .corner_radius(CornerRadius::same(8)),
        );
    }
    for st in &player.info.subtitle_tracks {
        ui.add_space(3.0);
        let active = player.subtitles_enabled && player.active_sub_track == Some(st.sub_ord);
        let tag = if st.is_text { "" } else { " [BITMAP]" };
        let lbl = if st.title.is_empty() {
            format!("#{} {} ({}){}", st.sub_ord + 1, st.language, st.codec, tag)
        } else {
            format!("#{} {} · {}{}", st.sub_ord + 1, st.language, truncate_end(&st.title, 16), tag)
        };
        let btn = ui
            .add_enabled(
                st.is_text,
                egui::Button::new(
                    egui::RichText::new(lbl)
                        .monospace()
                        .size(9.5)
                        .color(if active { p.sidebar_bg } else { p.sidebar_fg }),
                )
                .fill(if active { p.sidebar_fg } else { Color32::TRANSPARENT })
                .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                .corner_radius(CornerRadius::same(8)),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if btn.clicked() {
            pick_sub = Some(Some(st.sub_ord));
        }
    }
    if let Some(choice) = pick_sub {
        player.switch_subtitle_track(choice);
    }

    // Folder episode/video queue
    if player.playlist.len() > 1 {
        ui.add_space(10.0);
        draw_heavy_rule(ui, p.sidebar_rule);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("FOLDER MEDIA ({})", player.playlist.len()))
                    .size(10.0)
                    .color(p.sidebar_muted)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let s_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(egui_phosphor::regular::MAGNIFYING_GLASS)
                                .size(11.0)
                                .color(if player.folder_search_open { p.sidebar_bg } else { p.sidebar_fg }),
                        )
                        .fill(if player.folder_search_open { p.sidebar_fg } else { Color32::TRANSPARENT })
                        .stroke(Stroke::new(1.0_f32, p.sidebar_fg))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                track_tooltip(&s_btn, "SEARCH FOLDER VIDEO FILES");
                if s_btn.clicked() {
                    player.folder_search_open = !player.folder_search_open;
                    if !player.folder_search_open {
                        player.folder_search_query.clear();
                    }
                }
            });
        });
        if player.folder_search_open {
            ui.add_space(6.0);
            crate::theme::pill_search_bar(
                ui,
                &mut player.folder_search_query,
                "Search folder media...",
                ui.available_width(),
                true,
                p,
            );
        }
        ui.add_space(6.0);
        let fq = player.folder_search_query.trim().to_ascii_lowercase();
        let mut switch_to: Option<PathBuf> = None;
        for (i, vp) in player.playlist.iter().enumerate() {
            let is_cur = i == player.playlist_idx;
            let raw_name = vp
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("VIDEO");
            if !fq.is_empty() && !raw_name.to_ascii_lowercase().contains(&fq) {
                continue;
            }
            let name = raw_name.to_uppercase();
            let prefix = if is_cur { "▶ " } else { "   " };
            let resp = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}{}", prefix, truncate_end(&name, 24)))
                            .monospace()
                            .size(10.5)
                            .color(p.sidebar_fg)
                            .strong(),
                    )
                    .selectable(false)
                    .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() && !is_cur {
                switch_to = Some(vp.clone());
            }
        }
        if let Some(p_next) = switch_to {
            player.load_video(&p_next);
        }
    }
}

fn section_label(ui: &mut Ui, title: &str, p: &Palette) {
    ui.label(
        egui::RichText::new(title)
            .size(10.0)
            .color(p.sidebar_muted)
            .strong(),
    );
}

fn draw_tagged_rule(ui: &mut Ui, tag: &str, p: &Palette) {
    draw_tagged_subrule(ui, tag, p);
}

fn meta_field(ui: &mut Ui, label: &str, value: &str, tag: &str, p: &Palette) {
    tagged_meta_row(ui, label, value, &format!("[{}]", tag), p);
}

fn meta_two_col(
    ui: &mut Ui,
    l1: &str,
    v1: &str,
    l2: &str,
    v2: &str,
    tag: &str,
    p: &Palette,
) {
    tagged_meta_row(ui, &format!("{} / {}", l1, l2), &format!("{} · {}", v1, v2), &format!("[{}]", tag), p);
}

fn meta_hash(ui: &mut Ui, label: &str, hash: &str, p: &Palette) {
    let short = if hash.len() > 20 {
        format!("{}...{}", &hash[..10], &hash[hash.len() - 8..])
    } else {
        hash.to_string()
    };
    tagged_meta_row(ui, label, &short, "[SH]", p);
}

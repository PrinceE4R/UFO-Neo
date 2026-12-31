use crate::spring::{SpringF32, SpringVec2};
use crate::theme::{Palette, ThemeConfig, ThemeMode};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2,
};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

const MAX_RENDER_DIM: f32 = 3400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfColorFilter {
    Original,
    Themed,
    Duotone,
}

impl PdfColorFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "ORIGINAL",
            Self::Themed => "THEMED",
            Self::Duotone => "DUOTONE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfScaleMode {
    Fit,
    Fill,
    Free,
}

#[derive(Debug, Clone)]
pub struct PdfViewOptions {
    pub current_page: usize,
    pub zoom: f32,
    pub pan: Vec2,
    pub zoom_spring: SpringF32,
    pub pan_spring: SpringVec2,
    pub springs_initialized: bool,
    pub drag_vel: Vec2,
    pub scale_mode: PdfScaleMode,
    pub filter: PdfColorFilter,
    pub render_scale: f32,
    pub page_dirty: bool,
    pub filter_dirty: bool,
    pub show_text_panel: bool,
    pub last_theme_key: (bool, Color32, Color32, Color32),
}

impl Default for PdfViewOptions {
    fn default() -> Self {
        Self {
            current_page: 0,
            zoom: 1.0,
            pan: Vec2::ZERO,
            zoom_spring: SpringF32::snappy(1.0),
            pan_spring: SpringVec2::snappy(Vec2::ZERO),
            springs_initialized: false,
            drag_vel: Vec2::ZERO,
            scale_mode: PdfScaleMode::Fit,
            filter: PdfColorFilter::Original,
            render_scale: 2.0,
            page_dirty: true,
            filter_dirty: true,
            show_text_panel: false,
            last_theme_key: (
                true,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
                Color32::TRANSPARENT,
            ),
        }
    }
}

impl PdfViewOptions {
    pub fn set_fit(&mut self) {
        self.scale_mode = PdfScaleMode::Fit;
        self.pan_spring.set_target(Vec2::ZERO);
    }

    pub fn set_fill(&mut self) {
        self.scale_mode = PdfScaleMode::Fill;
        self.pan_spring.set_target(Vec2::ZERO);
    }

    pub fn set_zoom_target(&mut self, target_zoom: f32) {
        self.scale_mode = PdfScaleMode::Free;
        self.zoom_spring.target = target_zoom.clamp(0.1, 10.0);
    }
}

pub struct LoadedPdf {
    pub pdf: Pdf,
    pub raw_bytes: Vec<u8>,
    pub page_count: usize,
    pub current_page_pt: (f32, f32),
    pub cached_width: u32,
    pub cached_height: u32,
    pub raw_page_rgba: Vec<u8>,
    pub filtered_page_rgba: Vec<u8>,
    pub cached_text_page: Option<usize>,
    pub cached_page_text: String,
}

impl LoadedPdf {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        // PdfCraft safety cap: reject hostile >256 MB PDFs before parser allocation
        const MAX_PDF_BYTES: usize = 256 * 1024 * 1024;
        if bytes.len() > MAX_PDF_BYTES {
            return Err(format!("PDF exceeds 256 MB safety limit ({} MB)", bytes.len() / (1024 * 1024)));
        }
        let bytes_for_parse = bytes.clone();
        let pdf = std::panic::catch_unwind(move || Pdf::new(bytes_for_parse))
            .map_err(|_| "PDF parser panicked on malformed input".to_string())?
            .map_err(|e| format!("PDF parse error: {:?}", e))?;
        let pages = pdf.pages();
        let page_count = pages.len();
        if page_count == 0 {
            return Err("PDF contains 0 pages".to_string());
        }
        let current_page_pt = pages[0].render_dimensions();
        Ok(Self {
            pdf,
            raw_bytes: bytes,
            page_count,
            current_page_pt,
            cached_width: 0,
            cached_height: 0,
            raw_page_rgba: Vec::new(),
            filtered_page_rgba: Vec::new(),
            cached_text_page: None,
            cached_page_text: String::new(),
        })
    }

    pub fn rasterize_page(&mut self, page_idx: usize, desired_scale: f32) {
        let pages = self.pdf.pages();
        let idx = page_idx.min(pages.len().saturating_sub(1));
        let page = &pages[idx];
        let (raw_w, raw_h) = page.render_dimensions();
        // PdfCraft #1770 guard: sanitize non-finite / sub-pixel page dimensions so vello_common never allocates 0-width pixmaps
        let pt_w = if raw_w.is_finite() && raw_w >= 1.0 { raw_w } else { 612.0 };
        let pt_h = if raw_h.is_finite() && raw_h >= 1.0 { raw_h } else { 792.0 };
        self.current_page_pt = (pt_w, pt_h);

        let max_pt = pt_w.max(pt_h).max(1.0);
        let clamped_scale = desired_scale.clamp(0.75, (MAX_RENDER_DIM / max_pt).clamp(0.75, 4.0));

        let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let cache = RenderCache::new();
            hayro::render(
                page,
                &cache,
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &PixmapSettings {
                    x_scale: clamped_scale,
                    y_scale: clamped_scale,
                    bg_color: WHITE,
                },
            )
        }));
        let Ok(pixmap) = rendered else {
            self.cached_width = 0;
            self.cached_height = 0;
            self.raw_page_rgba.clear();
            return;
        };

        let w = pixmap.width() as u32;
        let h = pixmap.height() as u32;
        let mut rgba = pixmap.data_as_u8_slice().to_vec();

        // Convert premultiplied RGBA from hayro to straight RGBA for egui & image export
        for px in rgba.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a > 0 && a < 255 {
                px[0] = ((px[0] as u32 * 255 + a / 2) / a).min(255) as u8;
                px[1] = ((px[1] as u32 * 255 + a / 2) / a).min(255) as u8;
                px[2] = ((px[2] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }

        self.cached_width = w;
        self.cached_height = h;
        self.raw_page_rgba = rgba;
    }

    pub fn apply_filter(&mut self, filter: PdfColorFilter, theme_cfg: &ThemeConfig, p: &Palette) {
        match filter {
            PdfColorFilter::Original => {
                self.filtered_page_rgba = self.raw_page_rgba.clone();
            }
            PdfColorFilter::Themed => {
                self.filtered_page_rgba = apply_themed_pdf_filter(
                    &self.raw_page_rgba,
                    theme_cfg.mode == ThemeMode::Dark,
                    p.bg_canvas,
                    p.text_primary,
                    p.accent,
                );
            }
            PdfColorFilter::Duotone => {
                self.filtered_page_rgba = apply_duotone_pdf_filter(
                    &self.raw_page_rgba,
                    theme_cfg.mode == ThemeMode::Dark,
                    p.bg_canvas,
                    p.text_primary,
                    p.accent,
                );
            }
        }
    }

    pub fn active_rgba(&self) -> &[u8] {
        if !self.filtered_page_rgba.is_empty() {
            &self.filtered_page_rgba
        } else {
            &self.raw_page_rgba
        }
    }

    /// Ensure selectable text for `page_idx` is extracted and cached (uses `pdftotext` when installed,
    /// falling back to a built-in pure-Rust PDF stream text decoder).
    pub fn ensure_page_text(&mut self, page_idx: usize) -> &str {
        if self.cached_text_page != Some(page_idx) {
            let extracted = try_pdftotext_page(&self.raw_bytes, page_idx)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| extract_pdf_text_fallback(&self.raw_bytes));
            self.cached_page_text = if extracted.trim().is_empty() {
                "(No selectable text layer found on this page — scanned/image PDF.)".to_string()
            } else {
                extracted
            };
            self.cached_text_page = Some(page_idx);
        }
        &self.cached_page_text
    }
}

/// Render the interactive WGPU-backed PDF viewer with fast damped spring zoom/pan, Fit/Fill, and instant theme filtering.
#[allow(clippy::too_many_arguments)]
pub fn render_pdf_viewer(
    ui: &mut Ui,
    doc: &mut LoadedPdf,
    opts: &mut PdfViewOptions,
    tex: &mut Option<TextureHandle>,
    theme_cfg: &ThemeConfig,
    fullscreen: bool,
    p: &Palette,
) {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.033);

    if doc.page_count > 0 && opts.current_page >= doc.page_count {
        opts.current_page = doc.page_count - 1;
        opts.page_dirty = true;
    }

    // Keyboard page navigation (Left/Right, PageUp/PageDown, Home/End)
    let (prev_key, next_key, home_key, end_key) = ui.ctx().input(|i| {
        (
            i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::PageUp),
            i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::PageDown),
            i.key_pressed(egui::Key::Home),
            i.key_pressed(egui::Key::End),
        )
    });
    if prev_key && opts.current_page > 0 {
        opts.current_page -= 1;
        opts.page_dirty = true;
    }
    if next_key && opts.current_page + 1 < doc.page_count {
        opts.current_page += 1;
        opts.page_dirty = true;
    }
    if home_key && opts.current_page != 0 {
        opts.current_page = 0;
        opts.page_dirty = true;
    }
    if end_key && doc.page_count > 0 && opts.current_page != doc.page_count - 1 {
        opts.current_page = doc.page_count - 1;
        opts.page_dirty = true;
    }

    // Key directly on actual active Palette colors so Dark/Light, Major, and Minor changes update on the EXACT same frame!
    let theme_key = (
        theme_cfg.mode == ThemeMode::Dark,
        p.bg_canvas,
        p.text_primary,
        p.accent,
    );
    if opts.last_theme_key != theme_key {
        opts.last_theme_key = theme_key;
        if opts.filter != PdfColorFilter::Original {
            opts.filter_dirty = true;
        }
    }

    // 1. Rasterize page if page index or render quality changed
    if opts.page_dirty || doc.raw_page_rgba.is_empty() {
        doc.rasterize_page(opts.current_page, opts.render_scale);
        opts.page_dirty = false;
        opts.filter_dirty = true;
    }

    // 2. Apply color filter & upload WGPU texture immediately when dirty
    if opts.filter_dirty || tex.is_none() {
        doc.apply_filter(opts.filter, theme_cfg, p);
        if doc.cached_width > 0 && doc.cached_height > 0 {
            let ci = ColorImage::from_rgba_unmultiplied(
                [doc.cached_width as usize, doc.cached_height as usize],
                doc.active_rgba(),
            );
            let handle = ui.ctx().load_texture(
                format!(
                    "ufo_pdf_p{}_{}x{}",
                    opts.current_page, doc.cached_width, doc.cached_height
                ),
                ci,
                TextureOptions::LINEAR,
            );
            *tex = Some(handle);
        }
        opts.filter_dirty = false;
    }

    let avail = ui.available_rect_before_wrap();
    let (canvas_rect, resp) = ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
    let painter = ui.painter_at(canvas_rect);

    if fullscreen {
        painter.rect_filled(canvas_rect, CornerRadius::ZERO, p.bg_canvas);
    } else {
        painter.rect_filled(canvas_rect, CornerRadius::same(8), p.bg_canvas);
        painter.rect_stroke(
            canvas_rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, p.border_subtle),
            StrokeKind::Inside,
        );
    }

    let Some(texture) = tex.as_ref() else {
        painter.text(
            canvas_rect.center(),
            egui::Align2::CENTER_CENTER,
            "RENDERING PDF PAGE...",
            FontId::monospace(14.0),
            p.text_muted,
        );
        return;
    };

    let tex_size = texture.size_vec2();
    let pad = if fullscreen { 0.0 } else { 22.0 };
    let fit_w = (canvas_rect.width() - pad * 2.0).max(32.0);
    let fit_h = (canvas_rect.height() - pad * 2.0).max(32.0);
    let fit_scale = (fit_w / tex_size.x.max(1.0)).min(fit_h / tex_size.y.max(1.0));
    let fill_scale = (fit_w / tex_size.x.max(1.0)).max(fit_h / tex_size.y.max(1.0));

    if !opts.springs_initialized {
        let init_z = match opts.scale_mode {
            PdfScaleMode::Fit => fit_scale,
            PdfScaleMode::Fill => fill_scale,
            PdfScaleMode::Free => opts.zoom,
        };
        opts.zoom_spring.snap(init_z);
        opts.pan_spring.snap(Vec2::ZERO);
        opts.springs_initialized = true;
    }

    match opts.scale_mode {
        PdfScaleMode::Fit => {
            opts.zoom_spring.target = fit_scale;
            opts.pan_spring.set_target(Vec2::ZERO);
        }
        PdfScaleMode::Fill => {
            opts.zoom_spring.target = fill_scale;
            opts.pan_spring.set_target(Vec2::ZERO);
        }
        PdfScaleMode::Free => {}
    }

    // Native Touchpad pinch-to-zoom, two-finger scroll pan & Ctrl+Scroll zoom (toward cursor)
    if resp.hovered() {
        let (zoom_d, scroll_delta, ctrl_held) = ui.ctx().input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta,
                i.modifiers.command || i.modifiers.ctrl,
            )
        });
        if (zoom_d - 1.0).abs() > 0.001 {
            let old_target = opts.zoom_spring.target.max(0.001);
            let new_target = (old_target * zoom_d).clamp(0.1, 10.0);
            opts.scale_mode = PdfScaleMode::Free;
            opts.zoom_spring.target = new_target;

            if let Some(pointer) = resp.hover_pos() {
                let rel = pointer - (canvas_rect.center() + opts.pan_spring.target());
                let ratio = new_target / old_target;
                let new_pan = opts.pan_spring.target() - rel * (ratio - 1.0);
                opts.pan_spring.set_target(new_pan);
            }
            ui.ctx().request_repaint();
        } else if scroll_delta.y.abs() > 0.1 || scroll_delta.x.abs() > 0.1 {
            if ctrl_held || (opts.scale_mode == PdfScaleMode::Fit && scroll_delta.x.abs() < 0.1) {
                let factor = (1.0 + scroll_delta.y * 0.0022).clamp(0.70, 1.45);
                let old_target = opts.zoom_spring.target.max(0.001);
                let new_target = (old_target * factor).clamp(0.1, 10.0);
                opts.scale_mode = PdfScaleMode::Free;
                opts.zoom_spring.target = new_target;

                if let Some(pointer) = resp.hover_pos() {
                    let rel = pointer - (canvas_rect.center() + opts.pan_spring.target());
                    let ratio = new_target / old_target;
                    let new_pan = opts.pan_spring.target() - rel * (ratio - 1.0);
                    opts.pan_spring.set_target(new_pan);
                }
            } else {
                opts.scale_mode = PdfScaleMode::Free;
                let next_pan = opts.pan_spring.target() + scroll_delta * 1.15;
                opts.pan_spring.set_target(next_pan);
            }
            ui.ctx().request_repaint();
        }
    }

    // 1:1 locked drag pan (Left-Click, Middle-Click scroll-wheel hold, or Alt+Left-Click) + inertial fling
    let pdf_dragged = resp.dragged_by(egui::PointerButton::Primary)
        || resp.dragged_by(egui::PointerButton::Middle);
    let pdf_stopped = resp.drag_stopped_by(egui::PointerButton::Primary)
        || resp.drag_stopped_by(egui::PointerButton::Middle);
    if pdf_dragged {
        let delta = resp.drag_delta();
        opts.scale_mode = PdfScaleMode::Free;
        let next_pan = opts.pan_spring.value() + delta;
        opts.pan_spring.snap(next_pan);
        let inst_vel = delta / dt;
        opts.drag_vel = opts.drag_vel * 0.55 + inst_vel * 0.45;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        ui.ctx().request_repaint();
    } else if pdf_stopped {
        let fling = opts.drag_vel * 0.075;
        let clamped_fling = Vec2::new(fling.x.clamp(-340.0, 340.0), fling.y.clamp(-340.0, 340.0));
        let target = opts.pan_spring.value() + clamped_fling;
        opts.pan_spring.set_target(target);
        opts.drag_vel = Vec2::ZERO;
        ui.ctx().request_repaint();
    }

    // Double-click toggles smoothly between Fit and Fill
    if resp.double_clicked() {
        if opts.scale_mode == PdfScaleMode::Fit {
            opts.set_fill();
        } else {
            opts.set_fit();
        }
        ui.ctx().request_repaint();
    }

    // Advance fast damped springs
    let moving_z = opts.zoom_spring.step(dt);
    let moving_p = opts.pan_spring.step(dt);
    if moving_z || moving_p {
        ui.ctx().request_repaint();
    }

    opts.zoom = opts.zoom_spring.value.max(0.05);
    opts.pan = opts.pan_spring.value();

    let draw_size = tex_size * opts.zoom;
    let center = canvas_rect.center() + opts.pan;
    let page_rect = Rect::from_center_size(center, draw_size);

    // Subtle elevation shadow behind the PDF page
    if !fullscreen {
        let shadow_rect = page_rect.translate(Vec2::new(0.0, 4.0)).expand(2.0);
        painter.rect_filled(
            shadow_rect,
            CornerRadius::same(4),
            Color32::from_black_alpha(70),
        );
    }

    painter.image(
        texture.id(),
        page_rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );

    if !fullscreen {
        let border_col = if opts.filter == PdfColorFilter::Original {
            p.border_subtle
        } else {
            p.accent.gamma_multiply(0.35)
        };
        painter.rect_stroke(
            page_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, border_col),
            StrokeKind::Outside,
        );

        // Floating top-right pill bar for Selectable Text Mode & 1-click Copy Page Text
        let bar_rect = Rect::from_min_size(
            Pos2::new((canvas_rect.right() - 250.0).max(canvas_rect.left() + 8.0), canvas_rect.top() + 10.0),
            Vec2::new(240.0, 28.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let copy_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(format!("{} COPY PAGE", egui_phosphor::regular::COPY))
                                .monospace()
                                .size(10.0)
                                .color(p.text_primary),
                        )
                        .fill(p.bg_surface.gamma_multiply(0.92))
                        .stroke(Stroke::new(1.0_f32, p.border_subtle))
                        .corner_radius(CornerRadius::same(12)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if copy_btn.clicked() {
                    let txt = doc.ensure_page_text(opts.current_page).to_string();
                    ui.ctx().copy_text(txt);
                }
                let sel_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(format!("{} SELECT TEXT", egui_phosphor::regular::TEXT_T))
                                .monospace()
                                .size(10.0)
                                .color(if opts.show_text_panel { p.on_accent } else { p.text_primary }),
                        )
                        .fill(if opts.show_text_panel { p.accent } else { p.bg_surface.gamma_multiply(0.92) })
                        .stroke(Stroke::new(1.0_f32, if opts.show_text_panel { p.accent } else { p.border_subtle }))
                        .corner_radius(CornerRadius::same(12)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if sel_btn.clicked() {
                    opts.show_text_panel = !opts.show_text_panel;
                }
            });
        });

        // Selectable Text Drawer overlay (drag-highlight & Ctrl+C any text from the active PDF page!)
        if opts.show_text_panel {
            let page_text = doc.ensure_page_text(opts.current_page).to_string();
            let panel_w = (canvas_rect.width() * 0.42).clamp(260.0, 520.0);
            let panel_rect = Rect::from_min_max(
                Pos2::new(canvas_rect.right() - panel_w - 10.0, canvas_rect.top() + 44.0),
                Pos2::new(canvas_rect.right() - 10.0, canvas_rect.bottom() - 12.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect), |ui| {
                egui::Frame::new()
                    .fill(p.bg_surface.gamma_multiply(0.96))
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "PAGE {} TEXT (HIGHLIGHT & CTRL+C)",
                                    opts.current_page + 1
                                ))
                                .monospace()
                                .size(10.0)
                                .strong()
                                .color(p.accent_text),
                            );
                        });
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .id_salt(("pdf_sel_text", opts.current_page))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut buf = page_text;
                                ui.add_sized(
                                    ui.available_size(),
                                    egui::TextEdit::multiline(&mut buf)
                                        .font(FontId::proportional(13.0))
                                        .text_color(p.text_primary)
                                        .frame(false)
                                        .interactive(true),
                                );
                            });
                    });
            });
        }
    }
}

/// Smart Adaptive Theme Filter:
/// - Maps white PDF paper to the active theme canvas (`bg_canvas`) and dark ink to `text_primary`
/// - Harmonizes colorful charts, headings, badges, and illustrations into the user's active theme accent
///   hue while preserving relative hue separation so multi-color diagrams remain clearly distinguishable.
fn apply_themed_pdf_filter(
    src: &[u8],
    dark_mode: bool,
    bg: Color32,
    fg: Color32,
    accent: Color32,
) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    let (acc_h, acc_s, _) = rgb_to_hsl(
        accent.r() as f32 / 255.0,
        accent.g() as f32 / 255.0,
        accent.b() as f32 / 255.0,
    );

    let bg_r = bg.r() as f32 / 255.0;
    let bg_g = bg.g() as f32 / 255.0;
    let bg_b = bg.b() as f32 / 255.0;
    let fg_r = fg.r() as f32 / 255.0;
    let fg_g = fg.g() as f32 / 255.0;
    let fg_b = fg.b() as f32 / 255.0;

    for (s_px, d_px) in src.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let r = s_px[0] as f32 / 255.0;
        let g = s_px[1] as f32 / 255.0;
        let b = s_px[2] as f32 / 255.0;
        let a = s_px[3];

        let (h, s, l) = rgb_to_hsl(r, g, b);

        // Perceived ink strength: 0.0 = white paper, 1.0 = solid black ink
        let ink = (1.0 - l).clamp(0.0, 1.0);

        if s < 0.08 {
            let t = if dark_mode {
                ink.powf(0.88)
            } else {
                ink.powf(1.04)
            };
            let nr = lerp(bg_r, fg_r, t);
            let ng = lerp(bg_g, fg_g, t);
            let nb = lerp(bg_b, fg_b, t);
            d_px[0] = (nr * 255.0).clamp(0.0, 255.0) as u8;
            d_px[1] = (ng * 255.0).clamp(0.0, 255.0) as u8;
            d_px[2] = (nb * 255.0).clamp(0.0, 255.0) as u8;
            d_px[3] = a;
        } else {
            let chroma_weight = ((s - 0.08) / 0.25).clamp(0.0, 1.0);
            let themed_h = lerp_hue(acc_h, h, 0.24);
            let themed_s = (s * 0.72 + acc_s * 0.28).clamp(0.28, 0.96);

            let themed_l = if dark_mode {
                let inv_l = 1.0 - l;
                lerp(0.26, 0.76, inv_l.powf(0.82))
            } else {
                lerp(0.18, 0.62, l.powf(1.05))
            };

            let (cr, cg, cb) = hsl_to_rgb(themed_h, themed_s, themed_l);

            let t = if dark_mode { ink.powf(0.88) } else { ink };
            let nr = lerp(lerp(bg_r, fg_r, t), cr, chroma_weight);
            let ng = lerp(lerp(bg_g, fg_g, t), cg, chroma_weight);
            let nb = lerp(lerp(bg_b, fg_b, t), cb, chroma_weight);

            d_px[0] = (nr * 255.0).clamp(0.0, 255.0) as u8;
            d_px[1] = (ng * 255.0).clamp(0.0, 255.0) as u8;
            d_px[2] = (nb * 255.0).clamp(0.0, 255.0) as u8;
            d_px[3] = a;
        }
    }
    out
}

/// Stylized 3-stop Duotone filter mapping paper -> accent -> crisp text.
fn apply_duotone_pdf_filter(
    src: &[u8],
    dark_mode: bool,
    bg: Color32,
    fg: Color32,
    accent: Color32,
) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    let bg_rgb = [
        bg.r() as f32 / 255.0,
        bg.g() as f32 / 255.0,
        bg.b() as f32 / 255.0,
    ];
    let acc_rgb = [
        accent.r() as f32 / 255.0,
        accent.g() as f32 / 255.0,
        accent.b() as f32 / 255.0,
    ];
    let fg_rgb = [
        fg.r() as f32 / 255.0,
        fg.g() as f32 / 255.0,
        fg.b() as f32 / 255.0,
    ];

    for (s_px, d_px) in src.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let r = s_px[0] as f32 / 255.0;
        let g = s_px[1] as f32 / 255.0;
        let b = s_px[2] as f32 / 255.0;
        let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
        let ink = 1.0 - luma;

        let (nr, ng, nb) = if dark_mode {
            if ink < 0.55 {
                let t = ink / 0.55;
                (
                    lerp(bg_rgb[0], acc_rgb[0], t),
                    lerp(bg_rgb[1], acc_rgb[1], t),
                    lerp(bg_rgb[2], acc_rgb[2], t),
                )
            } else {
                let t = (ink - 0.55) / 0.45;
                (
                    lerp(acc_rgb[0], fg_rgb[0], t),
                    lerp(acc_rgb[1], fg_rgb[1], t),
                    lerp(acc_rgb[2], fg_rgb[2], t),
                )
            }
        } else if ink < 0.45 {
            let t = ink / 0.45;
            (
                lerp(bg_rgb[0], acc_rgb[0] * 0.72, t),
                lerp(bg_rgb[1], acc_rgb[1] * 0.72, t),
                lerp(bg_rgb[2], acc_rgb[2] * 0.72, t),
            )
        } else {
            let t = (ink - 0.45) / 0.55;
            (
                lerp(acc_rgb[0] * 0.72, fg_rgb[0], t),
                lerp(acc_rgb[1] * 0.72, fg_rgb[1], t),
                lerp(acc_rgb[2] * 0.72, fg_rgb[2], t),
            )
        };

        d_px[0] = (nr * 255.0).clamp(0.0, 255.0) as u8;
        d_px[1] = (ng * 255.0).clamp(0.0, 255.0) as u8;
        d_px[2] = (nb * 255.0).clamp(0.0, 255.0) as u8;
        d_px[3] = s_px[3];
    }
    out
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Shortest-arc circular hue interpolation (angles in 0.0..1.0).
#[inline]
fn lerp_hue(h1: f32, h2: f32, t: f32) -> f32 {
    let mut diff = h2 - h1;
    if diff > 0.5 {
        diff -= 1.0;
    } else if diff < -0.5 {
        diff += 1.0;
    }
    (h1 + diff * t).rem_euclid(1.0)
}

#[inline]
fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min).max(1e-6)
    } else {
        d / (max + min).max(1e-6)
    };
    let mut h = if (max - r).abs() < 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

#[inline]
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s < 1e-6 {
        return (l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue_to_rgb = |mut t: f32| -> f32 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            return p + (q - p) * 6.0 * t;
        }
        if t < 0.5 {
            return q;
        }
        if t < 2.0 / 3.0 {
            return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
        }
        p
    };
    (
        hue_to_rgb(h + 1.0 / 3.0),
        hue_to_rgb(h),
        hue_to_rgb(h - 1.0 / 3.0),
    )
}


fn try_pdftotext_page(raw_pdf: &[u8], page_idx: usize) -> Option<String> {
    let tmp = std::env::temp_dir().join(format!(
        "ufo_pdftxt_{}_{}.pdf",
        std::process::id(),
        page_idx
    ));
    std::fs::write(&tmp, raw_pdf).ok()?;
    let page_num = (page_idx + 1).to_string();
    let mut cmd = std::process::Command::new("pdftotext");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .args(["-f", &page_num, "-l", &page_num, "-layout"])
        .arg(&tmp)
        .arg("-")
        .output()
        .ok();
    let _ = std::fs::remove_file(&tmp);
    let out = out?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

/// Pure-Rust fallback PDF text extractor: decompresses FlateDecode content streams and decodes `Tj`/`TJ` text runs.
fn extract_pdf_text_fallback(raw: &[u8]) -> String {
    use std::io::Read;
    let mut out = String::new();
    let mut pos = 0usize;
    let mut streams_scanned = 0usize;

    while pos < raw.len() && streams_scanned < 40 && out.len() < 48_000 {
        let Some(rel) = raw[pos..].windows(6).position(|w| w == b"stream") else {
            break;
        };
        let mut s_start = pos + rel + 6;
        if s_start < raw.len() && raw[s_start] == b'\r' {
            s_start += 1;
        }
        if s_start < raw.len() && raw[s_start] == b'\n' {
            s_start += 1;
        }
        let Some(end_rel) = raw[s_start..].windows(9).position(|w| w == b"endstream") else {
            break;
        };
        let stream_slice = &raw[s_start..s_start + end_rel];
        pos = s_start + end_rel + 9;
        streams_scanned += 1;

        let mut decompressed = Vec::new();
        let data: &[u8] = {
            let mut dec = flate2::read::ZlibDecoder::new(stream_slice);
            if dec.read_to_end(&mut decompressed).is_ok() && !decompressed.is_empty() {
                &decompressed
            } else {
                stream_slice
            }
        };

        if !data.windows(2).any(|w| w == b"BT") {
            continue;
        }
        let text_chunk = extract_tj_strings_from_stream(data);
        if !text_chunk.trim().is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(text_chunk.trim());
        }
    }
    out
}

fn extract_tj_strings_from_stream(data: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    let n = data.len();
    while i < n {
        if data[i] == b'(' {
            i += 1;
            let mut depth = 1usize;
            let mut cur = String::new();
            while i < n && depth > 0 {
                let b = data[i];
                if b == b'\\' && i + 1 < n {
                    i += 1;
                    let esc = data[i];
                    match esc {
                        b'n' => cur.push('\n'),
                        b'r' => cur.push('\r'),
                        b't' => cur.push('\t'),
                        b'(' | b')' | b'\\' => cur.push(esc as char),
                        _ => {}
                    }
                    i += 1;
                    continue;
                }
                if b == b'(' {
                    depth += 1;
                    cur.push('(');
                } else if b == b')' {
                    depth -= 1;
                    if depth > 0 {
                        cur.push(')');
                    }
                } else if (0x20..=0x7E).contains(&b) {
                    cur.push(b as char);
                }
                i += 1;
            }
            if !cur.is_empty() {
                out.push_str(&cur);
            }
        } else if i + 1 < n && data[i] == b'T' && (data[i + 1] == b'd' || data[i + 1] == b'D' || data[i + 1] == b'*') {
            if !out.ends_with('\n') && !out.is_empty() {
                out.push('\n');
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

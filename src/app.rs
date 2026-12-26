use crate::detector::{detect_format, FileFormat};
use crate::encoding::decode_bytes;
use crate::image_cache::ImageCache;
use crate::metadata::FileMetadata;
use crate::spring::{
    begin_tooltip_frame, render_cursor_tooltip, track_tooltip, CursorTooltipState, SpringF32,
};
use crate::theme::{
    apply_theme, color_to_hex, setup_fonts, ColorSlot, Palette, ThemeConfig, ThemeMode,
};
use crate::ui::landing::render_landing;
use crate::ui::sidebar::{render_chamfered_toggle_tab, render_sidebar};
use crate::ui::topbar::{
    render_bottom_bar, render_color_picker_window, render_image_bottom_bar, render_pdf_bottom_bar,
    render_topbar, TabDescriptor,
};
use crate::viewers::image_decode::{decode_image_file, save_image_to_path, LoadedImage};
use crate::viewers::image_viewer::{render_image_viewer, ImageScaleMode, ImageViewOptions};
use crate::viewers::pdf_viewer::{render_pdf_viewer, LoadedPdf, PdfScaleMode, PdfViewOptions};
use crate::viewers::render_document_body;
use crate::viewers::text_common::TextViewOptions;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Margin, Pos2, Rect, ResizeDirection, Sense,
    Stroke, StrokeKind, TextureHandle, Vec2,
};
use std::path::{Path, PathBuf};

const LOGO_PNG: &[u8] = include_bytes!("../assets/Logo.png");
const SIDEBAR_WIDTH: f32 = 310.0;

pub struct OpenTab {
    pub metadata: FileMetadata,
    pub format: FileFormat,
    pub text_content: Option<String>,
    pub lines: Vec<String>,
    pub options: TextViewOptions,
    pub image_data: Option<LoadedImage>,
    pub image_options: ImageViewOptions,
    pub image_tex_2d: Option<TextureHandle>,
    pub image_tex_3d: Option<TextureHandle>,
    pub pdf_data: Option<LoadedPdf>,
    pub pdf_options: PdfViewOptions,
    pub pdf_tex: Option<TextureHandle>,
}

pub struct UfoApp {
    tabs: Vec<OpenTab>,
    active_tab: Option<usize>,
    recent_files: Vec<PathBuf>,
    theme_cfg: ThemeConfig,
    color_slot: ColorSlot,
    color_picker_open: bool,
    hex_input: String,
    sidebar_open: bool,
    sidebar_width_spring: SpringF32,
    paste_mode: bool,
    paste_input: String,
    search_open: bool,
    focus_search: bool,
    error_banner: Option<String>,
    copied_feedback: f32,
    saved_feedback: f32,
    logo_texture: Option<TextureHandle>,
    image_cache: ImageCache,
    theme_dirty: bool,
    was_maximized_before_fs: bool,
    pending_fs_enter: u8,
    pending_max_restore: u8,
    fs_exit_revealed: bool,
    fs_hud_spring: SpringF32,
    tooltip_state: CursorTooltipState,
}

impl UfoApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_files: Vec<PathBuf>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let logo_texture = load_logo_texture(&cc.egui_ctx);
        let theme_cfg = ThemeConfig::load_saved();
        apply_theme(&cc.egui_ctx, &theme_cfg);

        let mut app = Self {
            tabs: Vec::new(),
            active_tab: None,
            recent_files: Vec::new(),
            hex_input: color_to_hex(theme_cfg.active_major()),
            theme_cfg,
            color_slot: ColorSlot::Major,
            color_picker_open: false,
            sidebar_open: true,
            sidebar_width_spring: SpringF32::snappy(SIDEBAR_WIDTH),
            paste_mode: false,
            paste_input: String::new(),
            search_open: false,
            focus_search: false,
            error_banner: None,
            copied_feedback: 0.0,
            saved_feedback: 0.0,
            logo_texture,
            image_cache: ImageCache::default(),
            theme_dirty: false,
            was_maximized_before_fs: false,
            pending_fs_enter: 0,
            pending_max_restore: 0,
            fs_exit_revealed: false,
            fs_hud_spring: SpringF32::lively(0.0),
            tooltip_state: CursorTooltipState::default(),
        };

        for path in initial_files {
            app.open_file(&path);
        }

        app
    }

    pub fn open_file(&mut self, path: &Path) {
        self.error_banner = None;

        if let Some(existing) = self.tabs.iter().position(|t| t.metadata.full_path == path) {
            self.active_tab = Some(existing);
            return;
        }

        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.error_banner = Some(format!("FAILED TO OPEN {}: {}", path.display(), e));
                return;
            }
        };

        let format = detect_format(path, &bytes);
        let mut image_data: Option<LoadedImage> = None;
        let mut pdf_data: Option<LoadedPdf> = None;
        let (text_content, lines, enc, le) = match &format {
            FileFormat::Text { kind, .. } => {
                let decoded = decode_bytes(&bytes, *kind);
                let line_vec: Vec<String> = if decoded.text.is_empty() {
                    vec![String::new()]
                } else {
                    decoded.text.lines().map(|l| l.to_string()).collect()
                };
                (
                    Some(decoded.text),
                    line_vec,
                    Some(decoded.encoding_name),
                    Some(decoded.line_ending),
                )
            }
            FileFormat::Image { kind, .. } => match decode_image_file(path, &bytes, *kind) {
                Ok(img) => {
                    let info = format!("{}x{} {}", img.width, img.height, img.color_info);
                    image_data = Some(img);
                    (None, Vec::new(), Some(info), Some("RASTER".to_string()))
                }
                Err(e) => {
                    self.error_banner = Some(e);
                    return;
                }
            },
            FileFormat::Pdf => match LoadedPdf::from_bytes(bytes.clone()) {
                Ok(doc) => {
                    let info = format!("{} PAGES", doc.page_count);
                    pdf_data = Some(doc);
                    (None, Vec::new(), Some(info), Some("PDF".to_string()))
                }
                Err(e) => {
                    self.error_banner = Some(e);
                    return;
                }
            },
            FileFormat::UnsupportedPhase { .. } => (None, Vec::new(), None, None),
        };

        let metadata = FileMetadata::from_file(
            path,
            &bytes,
            enc.as_deref(),
            le.as_deref(),
            text_content.as_deref(),
        );

        let mut options = TextViewOptions::default();
        if let FileFormat::Text { kind, .. } = &format {
            options.wrap = matches!(kind, crate::detector::TextKind::PlainText);
        }

        self.tabs.push(OpenTab {
            metadata,
            format,
            text_content,
            lines,
            options,
            image_data,
            image_options: ImageViewOptions::default(),
            image_tex_2d: None,
            image_tex_3d: None,
            pdf_data,
            pdf_options: PdfViewOptions::default(),
            pdf_tex: None,
        });
        self.active_tab = Some(self.tabs.len() - 1);

        let pb = path.to_path_buf();
        self.recent_files.retain(|p| p != &pb);
        self.recent_files.insert(0, pb);
        self.recent_files.truncate(12);
    }

    fn pick_files_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            for p in paths {
                self.open_file(&p);
            }
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab = None;
            self.search_open = false;
        } else if let Some(active) = self.active_tab {
            if active >= self.tabs.len() {
                self.active_tab = Some(self.tabs.len() - 1);
            } else if active > idx {
                self.active_tab = Some(active - 1);
            }
        }
    }

    fn resave_active_tab(&mut self) {
        let Some(idx) = self.active_tab else { return; };
        let Some(tab) = self.tabs.get(idx) else { return; };

        if let Some(ref img) = tab.image_data {
            let stem = tab
                .metadata
                .full_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("image");
            let ext = tab.metadata.extension.to_ascii_lowercase();
            let default_ext = match ext.as_str() {
                "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "tga" | "ico" | "qoi" => {
                    ext.as_str()
                }
                _ => "png",
            };
            let default_name = format!("{}_resaved.{}", stem, default_ext);

            let mut dialog = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image", &["png"])
                .add_filter("JPEG Image", &["jpg", "jpeg"])
                .add_filter("WebP Image", &["webp"])
                .add_filter("BMP Bitmap", &["bmp"])
                .add_filter("TIFF Image", &["tiff", "tif"])
                .add_filter("TGA Targa", &["tga"])
                .add_filter("ICO Icon", &["ico"])
                .add_filter("QOI Image", &["qoi"]);

            if let Some(parent) = tab.metadata.full_path.parent() {
                dialog = dialog.set_directory(parent);
            }

            if let Some(dest) = dialog.save_file() {
                if let Some(rgba) = img.current_rgba(tab.image_options.current_frame) {
                    match save_image_to_path(rgba, img.width, img.height, &dest) {
                        Ok(()) => {
                            self.saved_feedback = 2.0;
                            self.error_banner = None;
                        }
                        Err(e) => {
                            self.error_banner = Some(e);
                        }
                    }
                }
            }
        } else if let Some(ref doc) = tab.pdf_data {
            let stem = tab
                .metadata
                .full_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("document");
            let page_num = tab.pdf_options.current_page + 1;
            let suffix = tab.pdf_options.filter.label().to_ascii_lowercase();
            let default_name = format!("{}_p{}_{}.png", stem, page_num, suffix);

            let mut dialog = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image (Current Rendered Page)", &["png"])
                .add_filter("JPEG Image (Current Rendered Page)", &["jpg", "jpeg"])
                .add_filter("WebP Image (Current Rendered Page)", &["webp"])
                .add_filter("PDF Document Copy", &["pdf"]);

            if let Some(parent) = tab.metadata.full_path.parent() {
                dialog = dialog.set_directory(parent);
            }

            if let Some(dest) = dialog.save_file() {
                let dest_ext = dest
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let res = if dest_ext == "pdf" {
                    std::fs::write(&dest, &doc.raw_bytes)
                        .map_err(|e| format!("Failed to save PDF copy: {}", e))
                } else {
                    save_image_to_path(
                        doc.active_rgba(),
                        doc.cached_width,
                        doc.cached_height,
                        &dest,
                    )
                };
                match res {
                    Ok(()) => {
                        self.saved_feedback = 2.0;
                        self.error_banner = None;
                    }
                    Err(e) => {
                        self.error_banner = Some(e);
                    }
                }
            }
        } else if let Some(ref text) = tab.text_content {
            let mut dialog = rfd::FileDialog::new().set_file_name(&tab.metadata.file_name);
            if let Some(parent) = tab.metadata.full_path.parent() {
                dialog = dialog.set_directory(parent);
            }
            if let Some(dest) = dialog.save_file() {
                match std::fs::write(&dest, text.as_bytes()) {
                    Ok(()) => {
                        self.saved_feedback = 2.0;
                        self.error_banner = None;
                    }
                    Err(e) => {
                        self.error_banner = Some(format!("Failed to save file: {}", e));
                    }
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut open_dialog = false;
        let mut save_active = false;
        let mut close_active = false;
        let mut toggle_search = false;
        let mut toggle_fullscreen = false;
        let mut zoom_delta = 0.0f32;
        let mut escape = false;

        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(egui::Key::O) {
                open_dialog = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::S) {
                save_active = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::W) {
                close_active = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::F) {
                toggle_search = true;
            }
            if i.key_pressed(egui::Key::F11) {
                toggle_fullscreen = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::Equals) {
                zoom_delta = 1.5;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::Minus) {
                zoom_delta = -1.5;
            }
            if i.key_pressed(egui::Key::Escape) {
                escape = true;
            }
        });

        if toggle_fullscreen {
            self.trigger_fullscreen_toggle(ctx);
        }
        if open_dialog {
            self.pick_files_dialog();
        }
        if save_active {
            self.resave_active_tab();
        }
        if close_active {
            if let Some(idx) = self.active_tab {
                self.close_tab(idx);
            }
        }
        if toggle_search && self.active_tab.is_some() {
            self.search_open = !self.search_open;
            if self.search_open {
                self.focus_search = true;
            }
        }
        if zoom_delta != 0.0 {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if tab.pdf_data.is_some() {
                        let factor = if zoom_delta > 0.0 { 1.25 } else { 1.0 / 1.25 };
                        tab.pdf_options
                            .set_zoom_target(tab.pdf_options.zoom_spring.target * factor);
                    } else if tab.image_data.is_some() {
                        let factor = if zoom_delta > 0.0 { 1.25 } else { 1.0 / 1.25 };
                        tab.image_options
                            .set_zoom_target(tab.image_options.zoom_spring.target * factor);
                    } else {
                        tab.options.font_size =
                            (tab.options.font_size + zoom_delta).clamp(10.0, 28.0);
                    }
                }
            }
        }
        if escape {
            let had_popup = self.search_open || self.paste_mode || self.color_picker_open;
            self.search_open = false;
            self.paste_mode = false;
            self.color_picker_open = false;
            let is_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            if !had_popup && is_fs {
                self.trigger_fullscreen_toggle(ctx);
            }
        }
    }

    fn trigger_fullscreen_toggle(&mut self, ctx: &egui::Context) {
        let (is_fs, is_max) = ctx.input(|i| {
            (
                i.viewport().fullscreen.unwrap_or(false),
                i.viewport().maximized.unwrap_or(false),
            )
        });
        if !is_fs {
            self.fs_exit_revealed = false;
            self.fs_hud_spring.snap(0.0);
            if is_max {
                self.was_maximized_before_fs = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                self.pending_fs_enter = 2;
                ctx.request_repaint();
            } else {
                self.was_maximized_before_fs = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            }
        } else {
            self.fs_exit_revealed = false;
            self.fs_hud_spring.snap(0.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            if self.was_maximized_before_fs {
                self.pending_max_restore = 2;
                ctx.request_repaint();
            }
        }
    }

    fn process_pending_viewport_transitions(&mut self, ctx: &egui::Context) {
        if self.pending_fs_enter > 0 {
            self.pending_fs_enter -= 1;
            if self.pending_fs_enter == 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            } else {
                ctx.request_repaint();
            }
        }
        if self.pending_max_restore > 0 {
            self.pending_max_restore -= 1;
            if self.pending_max_restore == 0 {
                self.was_maximized_before_fs = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            } else {
                ctx.request_repaint();
            }
        }
    }

    /// Chrome-style distraction-free Fullscreen top-edge HUD with fast Apple-style spring drop-in:
    /// `[ FIT ]   ( CORNERS_IN )   [ FILL ]`
    fn render_fullscreen_exit_overlay(&mut self, ctx: &egui::Context, p: &Palette) {
        let screen = ctx.screen_rect();
        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.05);
        let pointer_y = ctx.input(|i| i.pointer.hover_pos().map(|pos| pos.y - screen.top()));

        match pointer_y {
            Some(y) if y <= 8.0 => {
                self.fs_exit_revealed = true;
            }
            Some(y) if y <= 88.0 && self.fs_exit_revealed => {}
            _ => {
                self.fs_exit_revealed = false;
            }
        }

        self.fs_hud_spring.target = if self.fs_exit_revealed { 1.0 } else { 0.0 };
        if self.fs_hud_spring.step(dt) {
            ctx.request_repaint();
        }

        let anim = self.fs_hud_spring.value;
        if anim <= 0.01 {
            return;
        }

        // Determine current Fit/Fill state for active tab
        let (is_fit_active, is_fill_active) = self
            .active_tab
            .and_then(|i| self.tabs.get(i))
            .map(|tab| {
                if tab.image_data.is_some() {
                    (
                        tab.image_options.scale_mode == ImageScaleMode::Fit,
                        tab.image_options.scale_mode == ImageScaleMode::Fill,
                    )
                } else if tab.pdf_data.is_some() {
                    (
                        tab.pdf_options.scale_mode == PdfScaleMode::Fit,
                        tab.pdf_options.scale_mode == PdfScaleMode::Fill,
                    )
                } else {
                    (tab.options.wrap, !tab.options.wrap)
                }
            })
            .unwrap_or((false, false));

        let pill_w = 68.0;
        let pill_h = 34.0;
        let center_d = 46.0;
        let gap = 12.0;
        let total_w = pill_w + gap + center_d + gap + pill_w;
        let center_x = screen.center().x;
        let top_y = screen.top() - center_d - 10.0 + (center_d + 28.0) * anim;
        let hud_pos = Pos2::new(center_x - total_w * 0.5, top_y);
        let alpha = (anim.clamp(0.0, 1.0) * 238.0) as u8;

        let mut click_fit = false;
        let mut click_exit = false;
        let mut click_fill = false;

        egui::Area::new(egui::Id::new("ufo_fs_chrome_hud"))
            .order(egui::Order::Foreground)
            .fixed_pos(hud_pos)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    // 1. Left: FIT pill
                    let (fit_rect, fit_resp) =
                        ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::click());
                    paint_fs_pill(ui.painter(), fit_rect, "FIT", is_fit_active, fit_resp.hovered(), alpha, p);
                    let fit_resp = fit_resp.on_hover_cursor(CursorIcon::PointingHand);
                    track_tooltip(&fit_resp, "FIT CONTENT TO SCREEN");
                    if fit_resp.clicked() {
                        click_fit = true;
                    }

                    // 2. Center: Circular Exit Fullscreen button (CORNERS_IN)
                    let (exit_rect, exit_resp) =
                        ui.allocate_exact_size(Vec2::splat(center_d), Sense::click());
                    let hovered = exit_resp.hovered();
                    let bg = if hovered {
                        p.accent
                    } else {
                        Color32::from_rgba_unmultiplied(p.bg_canvas.r(), p.bg_canvas.g(), p.bg_canvas.b(), alpha)
                    };
                    let icon_col = if hovered { p.on_accent } else { p.accent };
                    let ring_col = Color32::from_rgba_unmultiplied(
                        p.accent.r(),
                        p.accent.g(),
                        p.accent.b(),
                        alpha,
                    );
                    let painter = ui.painter();
                    painter.circle_filled(exit_rect.center(), center_d * 0.5, bg);
                    painter.circle_stroke(exit_rect.center(), center_d * 0.5, Stroke::new(1.6, ring_col));
                    painter.text(
                        exit_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        egui_phosphor::regular::CORNERS_IN,
                        FontId::proportional(21.0),
                        icon_col,
                    );
                    let exit_resp = exit_resp.on_hover_cursor(CursorIcon::PointingHand);
                    track_tooltip(&exit_resp, "EXIT FULLSCREEN (F11 / ESC)");
                    if exit_resp.clicked() {
                        click_exit = true;
                    }

                    // 3. Right: FILL pill
                    let (fill_rect, fill_resp) =
                        ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::click());
                    paint_fs_pill(ui.painter(), fill_rect, "FILL", is_fill_active, fill_resp.hovered(), alpha, p);
                    let fill_resp = fill_resp.on_hover_cursor(CursorIcon::PointingHand);
                    track_tooltip(&fill_resp, "FILL SCREEN EDGE-TO-EDGE");
                    if fill_resp.clicked() {
                        click_fill = true;
                    }
                });
            });

        if click_fit {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if tab.image_data.is_some() {
                        tab.image_options.set_fit();
                    } else if tab.pdf_data.is_some() {
                        tab.pdf_options.set_fit();
                    } else {
                        tab.options.wrap = true;
                    }
                    ctx.request_repaint();
                }
            }
        }
        if click_fill {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if tab.image_data.is_some() {
                        tab.image_options.set_fill();
                    } else if tab.pdf_data.is_some() {
                        tab.pdf_options.set_fill();
                    } else {
                        tab.options.wrap = false;
                    }
                    ctx.request_repaint();
                }
            }
        }
        if click_exit {
            self.trigger_fullscreen_toggle(ctx);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            self.open_file(&path);
        }
    }
}

fn paint_fs_pill(
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    active: bool,
    hovered: bool,
    alpha: u8,
    p: &Palette,
) {
    let (bg, fg, stroke_col) = if active || hovered {
        (p.accent, p.on_accent, p.accent)
    } else {
        (
            Color32::from_rgba_unmultiplied(p.bg_canvas.r(), p.bg_canvas.g(), p.bg_canvas.b(), alpha),
            p.accent,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), alpha),
        )
    };
    painter.rect_filled(rect, CornerRadius::same(17), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(17),
        Stroke::new(1.4, stroke_col),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::monospace(11.5),
        fg,
    );
}

impl eframe::App for UfoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        begin_tooltip_frame(ctx);

        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.05);

        if self.theme_dirty {
            apply_theme(ctx, &self.theme_cfg);
            self.theme_cfg.save();
            self.theme_dirty = false;
        }

        if self.copied_feedback > 0.0 {
            self.copied_feedback = (self.copied_feedback - dt).max(0.0);
            ctx.request_repaint();
        }
        if self.saved_feedback > 0.0 {
            self.saved_feedback = (self.saved_feedback - dt).max(0.0);
            ctx.request_repaint();
        }

        self.process_pending_viewport_transitions(ctx);
        self.handle_shortcuts(ctx);
        self.handle_dropped_files(ctx);

        let is_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));

        // Smooth spring animation for sidebar collapse / expand
        self.sidebar_width_spring.target = if !is_fullscreen && self.sidebar_open {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        if self.sidebar_width_spring.step(dt) {
            ctx.request_repaint();
        }
        let anim_sidebar_w = self.sidebar_width_spring.value.clamp(0.0, SIDEBAR_WIDTH);

        let mut p = Palette::from_config(&self.theme_cfg);

        // 1. Right-hand collapsible System / Metadata Inspector panel (glides smoothly via spring)
        let mut sidebar_left_x = ctx.screen_rect().right();
        if !is_fullscreen && anim_sidebar_w > 4.0 {
            let panel_resp = egui::SidePanel::right("ufo_inspector")
                .resizable(false)
                .exact_width(anim_sidebar_w)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    let sidebar_actions = if let Some(idx) = self.active_tab {
                        if let Some(tab) = self.tabs.get_mut(idx) {
                            render_sidebar(
                                ui,
                                Some(&tab.metadata),
                                Some(&tab.format),
                                Some(tab.lines.as_slice()),
                                tab.image_data.as_mut(),
                                Some(&mut tab.image_options),
                                tab.image_tex_2d.as_ref(),
                                tab.pdf_data.as_ref(),
                                Some(&mut tab.pdf_options),
                                tab.pdf_tex.as_ref(),
                                &self.recent_files,
                                &p,
                            )
                        } else {
                            render_sidebar(
                                ui,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                &self.recent_files,
                                &p,
                            )
                        }
                    } else {
                        render_sidebar(
                            ui,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            &self.recent_files,
                            &p,
                        )
                    };
                    if let Some(path) = sidebar_actions.open_recent {
                        self.open_file(&path);
                    }
                });
            sidebar_left_x = panel_resp.response.rect.left();
        }

        // 2. Top frameless header bar & pill tabs (hidden in distraction-free F11 fullscreen)
        if !is_fullscreen {
            egui::TopBottomPanel::top("ufo_topbar")
                .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    let active_path = self
                        .active_tab
                        .and_then(|i| self.tabs.get(i))
                        .map(|t| t.metadata.full_path.display().to_string());

                    let descriptors: Vec<TabDescriptor<'_>> = self
                        .tabs
                        .iter()
                        .enumerate()
                        .map(|(i, t)| TabDescriptor {
                            title: &t.metadata.file_name,
                            active: self.active_tab == Some(i),
                        })
                        .collect();

                    let top_actions = render_topbar(
                        ui,
                        self.logo_texture.as_ref(),
                        active_path.as_deref(),
                        &descriptors,
                        &self.theme_cfg,
                        self.color_picker_open,
                        self.sidebar_open,
                        &p,
                    );

                    if let Some(idx) = top_actions.select_tab {
                        self.active_tab = Some(idx);
                    }
                    if let Some(idx) = top_actions.close_tab {
                        self.close_tab(idx);
                    }
                    if top_actions.open_new_file {
                        self.pick_files_dialog();
                    }
                    if top_actions.go_home {
                        self.active_tab = None;
                        self.search_open = false;
                    }
                    if top_actions.toggle_theme {
                        self.theme_cfg.mode = match self.theme_cfg.mode {
                            ThemeMode::Dark => ThemeMode::Light,
                            ThemeMode::Light => ThemeMode::Dark,
                        };
                        self.hex_input = color_to_hex(self.theme_cfg.active_slot(self.color_slot));
                        self.theme_dirty = true;
                    }
                    if top_actions.toggle_color_picker {
                        self.color_picker_open = !self.color_picker_open;
                        self.hex_input = color_to_hex(self.theme_cfg.active_slot(self.color_slot));
                    }
                    if top_actions.toggle_fullscreen {
                        self.trigger_fullscreen_toggle(ctx);
                    }
                });
        }

        // Apply theme IMMEDIATELY if topbar toggled Dark/Light so PDF THEMED/DUOTONE updates on THIS exact frame!
        if self.theme_dirty {
            apply_theme(ctx, &self.theme_cfg);
            self.theme_cfg.save();
            p = Palette::from_config(&self.theme_cfg);
            self.theme_dirty = false;
            ctx.request_repaint();
        }

        // 3. Bottom viewer status & control bar (hidden in distraction-free F11 fullscreen)
        let mut request_resave = false;
        if !is_fullscreen {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    egui::TopBottomPanel::bottom("ufo_bottombar")
                        .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
                        .show(ctx, |ui| {
                            if let Some(ref img) = tab.image_data {
                                if render_image_bottom_bar(
                                    ui,
                                    img,
                                    &mut tab.image_options,
                                    self.saved_feedback,
                                    &p,
                                ) {
                                    request_resave = true;
                                }
                            } else if let Some(ref doc) = tab.pdf_data {
                                if render_pdf_bottom_bar(
                                    ui,
                                    doc,
                                    &mut tab.pdf_options,
                                    self.saved_feedback,
                                    &p,
                                ) {
                                    request_resave = true;
                                }
                            } else if render_bottom_bar(
                                ui,
                                &tab.metadata,
                                &tab.format,
                                tab.text_content.as_deref(),
                                &mut tab.options,
                                &mut self.search_open,
                                &mut self.focus_search,
                                &mut self.copied_feedback,
                                self.saved_feedback,
                                &p,
                            ) {
                                request_resave = true;
                            }
                        });
                }
            }
        }
        if request_resave {
            self.resave_active_tab();
        }

        // 4. Floating Theme & Major/Minor Color Picker window (run before CentralPanel so live PDF filter updates same-frame!)
        if !is_fullscreen
            && render_color_picker_window(
                ctx,
                &mut self.color_picker_open,
                &mut self.theme_cfg,
                &mut self.color_slot,
                &mut self.hex_input,
                &p,
            )
        {
            apply_theme(ctx, &self.theme_cfg);
            self.theme_cfg.save();
            p = Palette::from_config(&self.theme_cfg);
            ctx.request_repaint();
        }

        // 5. Central canvas: Landing screen or Active File Viewer (100% edge-to-edge in F11 fullscreen)
        let mut pending_open_link: Option<PathBuf> = None;
        let canvas_margin = if is_fullscreen {
            Margin::same(0)
        } else {
            Margin::symmetric(16, 12)
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                if let Some(idx) = self.active_tab {
                    if let Some(tab) = self.tabs.get_mut(idx) {
                        egui::Frame::new()
                            .inner_margin(canvas_margin)
                            .show(ui, |ui| {
                                if let Some(ref mut img) = tab.image_data {
                                    render_image_viewer(
                                        ui,
                                        img,
                                        &mut tab.image_options,
                                        &mut tab.image_tex_2d,
                                        &mut tab.image_tex_3d,
                                        is_fullscreen,
                                        &p,
                                    );
                                } else if let Some(ref mut doc) = tab.pdf_data {
                                    render_pdf_viewer(
                                        ui,
                                        doc,
                                        &mut tab.pdf_options,
                                        &mut tab.pdf_tex,
                                        &self.theme_cfg,
                                        is_fullscreen,
                                        &p,
                                    );
                                } else {
                                    let act = render_document_body(
                                        ui,
                                        &tab.metadata.full_path,
                                        &tab.format,
                                        tab.text_content.as_deref(),
                                        &tab.lines,
                                        &mut self.image_cache,
                                        &mut tab.options,
                                        &p,
                                    );
                                    pending_open_link = act.open_file;
                                }
                            });
                    }
                } else {
                    let landing_actions = render_landing(
                        ui,
                        &mut self.paste_mode,
                        &mut self.paste_input,
                        self.error_banner.as_deref(),
                        &p,
                    );
                    if landing_actions.choose_file {
                        self.pick_files_dialog();
                    }
                    if let Some(path_str) = landing_actions.open_pasted_path {
                        self.open_file(Path::new(&path_str));
                        self.paste_input.clear();
                        self.paste_mode = false;
                    }
                }
            });

        if let Some(linked_path) = pending_open_link {
            self.open_file(&linked_path);
        }

        // 6. Floating chamfered collapse/expand handle tab (tracks spring-animated sidebar edge)
        if !is_fullscreen {
            if render_chamfered_toggle_tab(ctx, self.sidebar_open, sidebar_left_x, &p) {
                self.sidebar_open = !self.sidebar_open;
            }
        }

        // 7. Chrome-style top-edge Fullscreen HUD: [ FIT ] ( ⤢ ) [ FILL ]
        if is_fullscreen {
            self.render_fullscreen_exit_overlay(ctx, &p);
        }

        // 8. Frameless window edge/corner resizing (when not maximized/fullscreen)
        handle_frameless_resize(ctx);

        // 9. Drag-and-drop hover overlay
        let is_hovering_file = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if is_hovering_file {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop_overlay"),
            ));
            painter.rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(190));
            painter.rect_stroke(
                screen.shrink(16.0),
                CornerRadius::same(16),
                Stroke::new(3.0, p.accent),
                StrokeKind::Inside,
            );
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                "DROP FILE TO OPEN IN UFO-NEO",
                egui::FontId::proportional(24.0),
                p.accent,
            );
        }

        // 10. Smooth spring-following cursor tooltip overlay
        render_cursor_tooltip(
            ctx,
            &mut self.tooltip_state,
            p.bg_surface,
            p.text_primary,
            p.accent,
        );
    }
}

/// Enable smooth native resizing from all 4 edges & 4 corners when running frameless.
fn handle_frameless_resize(ctx: &egui::Context) {
    let is_max_or_fs = ctx.input(|i| {
        i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
    });
    if is_max_or_fs {
        return;
    }

    let screen = ctx.screen_rect();
    let edge = 5.0;
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };

    let left = pos.x <= screen.left() + edge;
    let right = pos.x >= screen.right() - edge;
    let top = pos.y <= screen.top() + edge;
    let bottom = pos.y >= screen.bottom() - edge;

    let (dir, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        _ => return,
    };

    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }

    let _ = (Pos2::ZERO, Rect::NOTHING, Sense::hover());
}

fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let img = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("ufo_logo", color_image, egui::TextureOptions::LINEAR))
}

pub fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

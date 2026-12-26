use crate::spring::{SpringF32, SpringVec2};
use crate::theme::Palette;
use crate::viewers::image_decode::{
    render_3d_equirectangular, tonemap_hdr_rgba, ChannelView, LoadedImage, ToneMapMode,
};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageScaleMode {
    Fit,
    Fill,
    Free,
}

#[derive(Debug, Clone)]
pub struct ImageViewOptions {
    pub zoom: f32,
    pub pan: Vec2,
    pub zoom_spring: SpringF32,
    pub pan_spring: SpringVec2,
    pub springs_initialized: bool,
    pub drag_vel: Vec2,
    pub scale_mode: ImageScaleMode,
    pub checkerboard: bool,
    pub rotation_steps: u8, // 0, 1, 2, 3 (x 90 deg clockwise)
    pub playing: bool,
    pub current_frame: usize,
    pub frame_accum_ms: f32,
    pub is_3d_view: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_deg: f32,
    pub yaw_spring: SpringF32,
    pub pitch_spring: SpringF32,
    pub fov_spring: SpringF32,
    pub exposure_ev: f32,
    pub gamma: f32,
    pub tonemap: ToneMapMode,
    pub channel: ChannelView,
    pub hover_pixel: Option<(u32, u32, [u8; 4])>,
    pub texture_dirty: bool,
    pub hdr_dirty: bool,
    pub sphere_dirty: bool,
}

impl Default for ImageViewOptions {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
            zoom_spring: SpringF32::snappy(1.0),
            pan_spring: SpringVec2::snappy(Vec2::ZERO),
            springs_initialized: false,
            drag_vel: Vec2::ZERO,
            scale_mode: ImageScaleMode::Fit,
            checkerboard: true,
            rotation_steps: 0,
            playing: true,
            current_frame: 0,
            frame_accum_ms: 0.0,
            is_3d_view: false,
            yaw: 0.0,
            pitch: 0.0,
            fov_deg: 75.0,
            yaw_spring: SpringF32::snappy(0.0),
            pitch_spring: SpringF32::snappy(0.0),
            fov_spring: SpringF32::snappy(75.0),
            exposure_ev: 0.0,
            gamma: 2.2,
            tonemap: ToneMapMode::Aces,
            channel: ChannelView::Rgb,
            hover_pixel: None,
            texture_dirty: true,
            hdr_dirty: false,
            sphere_dirty: true,
        }
    }
}

impl ImageViewOptions {
    pub fn set_fit(&mut self) {
        self.scale_mode = ImageScaleMode::Fit;
        self.pan_spring.set_target(Vec2::ZERO);
    }

    pub fn set_fill(&mut self) {
        self.scale_mode = ImageScaleMode::Fill;
        self.pan_spring.set_target(Vec2::ZERO);
    }

    pub fn set_zoom_target(&mut self, target_zoom: f32) {
        self.scale_mode = ImageScaleMode::Free;
        self.zoom_spring.target = target_zoom.clamp(0.05, 32.0);
    }
}

/// Render the interactive 2D / 3D Image Viewer inside the central canvas with fast Apple-style spring physics.
#[allow(clippy::too_many_arguments)]
pub fn render_image_viewer(
    ui: &mut Ui,
    img: &mut LoadedImage,
    opts: &mut ImageViewOptions,
    tex_2d: &mut Option<TextureHandle>,
    tex_3d: &mut Option<TextureHandle>,
    fullscreen: bool,
    p: &Palette,
) {
    // 1. Advance animated GIF / WebP / AVIF playback
    if img.is_animated() && opts.playing {
        let dt_ms = ui.ctx().input(|i| i.unstable_dt * 1000.0).min(100.0);
        opts.frame_accum_ms += dt_ms;
        let frame_delay = img.frames[opts.current_frame % img.frames.len()]
            .delay_ms
            .max(20) as f32;
        if opts.frame_accum_ms >= frame_delay {
            opts.frame_accum_ms -= frame_delay;
            opts.current_frame = (opts.current_frame + 1) % img.frames.len();
            opts.texture_dirty = true;
            opts.sphere_dirty = true;
        }
        ui.ctx().request_repaint();
    }

    // 2. Re-tonemap HDR / EXR if Exposure, Gamma, ToneMap, or Channel changed
    if opts.hdr_dirty {
        if let Some(ref hdr) = img.hdr_rgb {
            let mapped = tonemap_hdr_rgba(
                hdr,
                opts.exposure_ev,
                opts.gamma,
                opts.tonemap,
                opts.channel,
            );
            if let Some(f0) = img.frames.first_mut() {
                f0.rgba = mapped;
            }
        }
        opts.hdr_dirty = false;
        opts.texture_dirty = true;
        opts.sphere_dirty = true;
    }

    // 3. Upload 2D texture when dirty or missing
    if opts.texture_dirty || tex_2d.is_none() {
        if let Some(rgba) = img.current_rgba(opts.current_frame) {
            let (rw, rh, rotated_pixels) =
                rotate_rgba(rgba, img.width, img.height, opts.rotation_steps);
            let ci = ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], &rotated_pixels);
            let handle = ui.ctx().load_texture(
                format!("ufo_img_2d_{}x{}", rw, rh),
                ci,
                TextureOptions::LINEAR,
            );
            *tex_2d = Some(handle);
        }
        opts.texture_dirty = false;
    }

    // Optional decode notice banner (hidden in distraction-free fullscreen)
    if !fullscreen {
        if let Some(ref notice) = img.decode_notice {
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0, p.border_strong))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(egui_phosphor::regular::INFO)
                                .size(14.0)
                                .color(p.accent_text),
                        );
                        ui.label(
                            egui::RichText::new(notice)
                                .monospace()
                                .size(11.0)
                                .color(p.text_secondary),
                        );
                    });
                });
            ui.add_space(6.0);
        }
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
            Stroke::new(1.0, p.border_subtle),
            StrokeKind::Inside,
        );
    }

    if opts.is_3d_view {
        render_3d_viewport(ui, &painter, canvas_rect, &resp, img, opts, tex_3d, fullscreen, p);
    } else {
        render_2d_viewport(
            ui,
            &painter,
            canvas_rect,
            &resp,
            img,
            opts,
            tex_2d.as_ref(),
            fullscreen,
            p,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_2d_viewport(
    ui: &mut Ui,
    painter: &egui::Painter,
    canvas_rect: Rect,
    resp: &egui::Response,
    img: &LoadedImage,
    opts: &mut ImageViewOptions,
    tex_2d: Option<&TextureHandle>,
    fullscreen: bool,
    p: &Palette,
) {
    let Some(tex) = tex_2d else {
        painter.text(
            canvas_rect.center(),
            egui::Align2::CENTER_CENTER,
            "NO IMAGE DATA",
            FontId::monospace(14.0),
            p.text_muted,
        );
        return;
    };

    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.05);
    let tex_size = tex.size_vec2();
    let pad = if fullscreen { 0.0 } else { 24.0 };
    let fit_w = (canvas_rect.width() - pad * 2.0).max(32.0);
    let fit_h = (canvas_rect.height() - pad * 2.0).max(32.0);
    let fit_scale = (fit_w / tex_size.x.max(1.0)).min(fit_h / tex_size.y.max(1.0));
    let fill_scale = (fit_w / tex_size.x.max(1.0)).max(fit_h / tex_size.y.max(1.0));

    if !opts.springs_initialized {
        let init_z = match opts.scale_mode {
            ImageScaleMode::Fit => fit_scale,
            ImageScaleMode::Fill => fill_scale,
            ImageScaleMode::Free => opts.zoom,
        };
        opts.zoom_spring.snap(init_z);
        opts.pan_spring.snap(Vec2::ZERO);
        opts.springs_initialized = true;
    }

    match opts.scale_mode {
        ImageScaleMode::Fit => {
            opts.zoom_spring.target = fit_scale;
            opts.pan_spring.set_target(Vec2::ZERO);
        }
        ImageScaleMode::Fill => {
            opts.zoom_spring.target = fill_scale;
            opts.pan_spring.set_target(Vec2::ZERO);
        }
        ImageScaleMode::Free => {}
    }

    // Handle smooth scroll zoom anchored toward the mouse cursor
    if resp.hovered() {
        let scroll_y = ui.ctx().input(|i| i.raw_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            let factor = (1.0 + scroll_y * 0.0022).clamp(0.70, 1.45);
            let old_target = opts.zoom_spring.target.max(0.001);
            let new_target = (old_target * factor).clamp(0.05, 32.0);
            opts.scale_mode = ImageScaleMode::Free;
            opts.zoom_spring.target = new_target;

            if let Some(pointer) = resp.hover_pos() {
                let rel = pointer - (canvas_rect.center() + opts.pan_spring.target());
                let ratio = new_target / old_target;
                let new_pan = opts.pan_spring.target() - rel * (ratio - 1.0);
                opts.pan_spring.set_target(new_pan);
            }
            ui.ctx().request_repaint();
        }
    }

    // Handle drag pan with tactile spring + momentum fling on release
    if resp.dragged_by(egui::PointerButton::Primary) {
        let delta = resp.drag_delta();
        opts.scale_mode = ImageScaleMode::Free;
        let next_pan = opts.pan_spring.target() + delta;
        opts.pan_spring.set_target(next_pan);
        // Keep immediate responsiveness while dragging, then spring-coast on release
        opts.pan_spring.x.value = opts.pan_spring.x.value * 0.35 + next_pan.x * 0.65;
        opts.pan_spring.y.value = opts.pan_spring.y.value * 0.35 + next_pan.y * 0.65;
        opts.drag_vel = delta / dt;
        ui.ctx().request_repaint();
    } else if resp.drag_stopped_by(egui::PointerButton::Primary) {
        // Apply fast Apple-style inertial fling proportional to release velocity
        let fling = opts.drag_vel * 0.085;
        let clamped_fling = Vec2::new(fling.x.clamp(-320.0, 320.0), fling.y.clamp(-320.0, 320.0));
        let target = opts.pan_spring.target() + clamped_fling;
        opts.pan_spring.set_target(target);
        opts.drag_vel = Vec2::ZERO;
        ui.ctx().request_repaint();
    }

    // Double-click toggles between Fit and Fill smoothly
    if resp.double_clicked() {
        if opts.scale_mode == ImageScaleMode::Fit {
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

    opts.zoom = opts.zoom_spring.value.max(0.01);
    opts.pan = opts.pan_spring.value();

    let draw_size = tex_size * opts.zoom;
    let center = canvas_rect.center() + opts.pan;
    let img_rect = Rect::from_center_size(center, draw_size);

    // Draw transparency checkerboard behind image
    if opts.checkerboard && img.has_alpha {
        paint_checkerboard(painter, img_rect.intersect(canvas_rect), 12.0);
    }

    painter.image(
        tex.id(),
        img_rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );

    // Subtle border around image (omitted in fullscreen wallpaper view)
    if !fullscreen {
        painter.rect_stroke(
            img_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, p.border_subtle),
            StrokeKind::Outside,
        );
    }

    // Pixel inspector on hover
    opts.hover_pixel = None;
    if let Some(pos) = resp.hover_pos() {
        if img_rect.contains(pos) {
            let u = (pos.x - img_rect.left()) / img_rect.width().max(1.0);
            let v = (pos.y - img_rect.top()) / img_rect.height().max(1.0);
            let px = ((u * img.width as f32) as u32).min(img.width.saturating_sub(1));
            let py = ((v * img.height as f32) as u32).min(img.height.saturating_sub(1));
            if let Some(rgba) = img.current_rgba(opts.current_frame) {
                let idx = ((py as usize) * (img.width as usize) + (px as usize)) * 4;
                if idx + 3 < rgba.len() {
                    opts.hover_pixel = Some((
                        px,
                        py,
                        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]],
                    ));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_3d_viewport(
    ui: &mut Ui,
    painter: &egui::Painter,
    canvas_rect: Rect,
    resp: &egui::Response,
    img: &LoadedImage,
    opts: &mut ImageViewOptions,
    tex_3d: &mut Option<TextureHandle>,
    fullscreen: bool,
    p: &Palette,
) {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.05);

    // Drag to orbit 360° equirectangular sphere with spring smoothing
    if resp.dragged_by(egui::PointerButton::Primary) {
        let delta = resp.drag_delta();
        opts.yaw_spring.target -= delta.x * 0.0068;
        opts.pitch_spring.target = (opts.pitch_spring.target + delta.y * 0.0068).clamp(-1.48, 1.48);
        opts.sphere_dirty = true;
    }

    // Scroll to adjust 3D FOV smoothly
    if resp.hovered() {
        let scroll_y = ui.ctx().input(|i| i.raw_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            opts.fov_spring.target = (opts.fov_spring.target - scroll_y * 0.09).clamp(25.0, 120.0);
            opts.sphere_dirty = true;
        }
    }

    // Double-click resets 3D camera smoothly
    if resp.double_clicked() {
        opts.yaw_spring.target = 0.0;
        opts.pitch_spring.target = 0.0;
        opts.fov_spring.target = 75.0;
        opts.sphere_dirty = true;
    }

    // Sync slider/external changes into spring targets
    if (opts.fov_deg - opts.fov_spring.value).abs() > 0.2 {
        opts.fov_spring.target = opts.fov_deg;
    }

    let m1 = opts.yaw_spring.step(dt);
    let m2 = opts.pitch_spring.step(dt);
    let m3 = opts.fov_spring.step(dt);
    if m1 || m2 || m3 {
        opts.yaw = opts.yaw_spring.value;
        opts.pitch = opts.pitch_spring.value;
        opts.fov_deg = opts.fov_spring.value;
        opts.sphere_dirty = true;
        ui.ctx().request_repaint();
    }

    // Render 3D equirectangular projection into a crisp software framebuffer
    if opts.sphere_dirty || tex_3d.is_none() {
        if let Some(src_rgba) = img.current_rgba(opts.current_frame) {
            let aspect = (canvas_rect.width() / canvas_rect.height().max(1.0)).clamp(0.5, 3.0);
            let out_h = 380usize;
            let out_w = ((out_h as f32 * aspect) as usize).clamp(320, 760);
            let pixels = render_3d_equirectangular(
                src_rgba,
                img.width,
                img.height,
                out_w,
                out_h,
                opts.yaw,
                opts.pitch,
                opts.fov_deg,
            );
            let ci = ColorImage::from_rgba_unmultiplied([out_w, out_h], &pixels);
            let handle = ui
                .ctx()
                .load_texture("ufo_img_3d_sphere", ci, TextureOptions::LINEAR);
            *tex_3d = Some(handle);
        }
        opts.sphere_dirty = false;
    }

    if let Some(tex) = tex_3d.as_ref() {
        painter.image(
            tex.id(),
            if fullscreen {
                canvas_rect
            } else {
                canvas_rect.shrink(1.0)
            },
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    if fullscreen {
        return;
    }

    // Sleek minimal HUD badge in top-left of 3D viewport
    let yaw_deg = opts.yaw.to_degrees().rem_euclid(360.0);
    let pitch_deg = opts.pitch.to_degrees();
    let hud_text = format!(
        "3D SPHERE VIEW  //  YAW {:.0}°  PITCH {:+.0}°  FOV {:.0}°  ·  DRAG TO ORBIT",
        yaw_deg, pitch_deg, opts.fov_deg
    );
    let hud_rect = Rect::from_min_size(
        Pos2::new(canvas_rect.left() + 14.0, canvas_rect.top() + 14.0),
        Vec2::new(470.0_f32.min(canvas_rect.width() - 28.0), 26.0),
    );
    painter.rect_filled(
        hud_rect,
        CornerRadius::same(13),
        Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 200),
    );
    painter.rect_stroke(
        hud_rect,
        CornerRadius::same(13),
        Stroke::new(1.0, p.accent),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(hud_rect.left() + 12.0, hud_rect.center().y),
        egui::Align2::LEFT_CENTER,
        hud_text,
        FontId::monospace(10.5),
        p.accent,
    );
}

fn paint_checkerboard(painter: &egui::Painter, rect: Rect, tile: f32) {
    let c1 = Color32::from_rgb(0x22, 0x22, 0x26);
    let c2 = Color32::from_rgb(0x32, 0x32, 0x38);
    let cols = ((rect.width() / tile).ceil() as usize).min(256);
    let rows = ((rect.height() / tile).ceil() as usize).min(256);
    for r in 0..rows {
        for c in 0..cols {
            let x0 = rect.left() + c as f32 * tile;
            let y0 = rect.top() + r as f32 * tile;
            let x1 = (x0 + tile).min(rect.right());
            let y1 = (y0 + tile).min(rect.bottom());
            let col = if (r + c) % 2 == 0 { c1 } else { c2 };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)),
                CornerRadius::ZERO,
                col,
            );
        }
    }
}

fn rotate_rgba(src: &[u8], w: u32, h: u32, steps: u8) -> (u32, u32, Vec<u8>) {
    let steps = steps % 4;
    if steps == 0 {
        return (w, h, src.to_vec());
    }
    let sw = w as usize;
    let sh = h as usize;
    let (dw, dh) = if steps % 2 == 1 { (sh, sw) } else { (sw, sh) };
    let mut dst = vec![0u8; dw * dh * 4];
    for y in 0..sh {
        for x in 0..sw {
            let (nx, ny) = match steps {
                1 => (sh - 1 - y, x),
                2 => (sw - 1 - x, sh - 1 - y),
                3 => (y, sw - 1 - x),
                _ => (x, y),
            };
            let si = (y * sw + x) * 4;
            let di = (ny * dw + nx) * 4;
            if si + 3 < src.len() && di + 3 < dst.len() {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
    }
    (dw as u32, dh as u32, dst)
}

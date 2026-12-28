use crate::spring::{SpringF32, SpringVec2};
use crate::theme::Palette;
use crate::viewers::model3d_viewer::{resolve_nav_drag_action, NavDragAction, NavPreset3D};
use crate::viewers::image_decode::{
    render_3d_equirectangular, tonemap_hdr_rgba, ChannelView, LoadedImage, ToneMapMode,
};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureFilter, TextureHandle, TextureOptions, TextureWrapMode, Ui, Vec2,
};
use resvg::tiny_skia;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageScaleMode {
    Fit,
    Fill,
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Image3DShape {
    EnvSphere,
    Sphere,
    Cube,
    Plane,
    Cylinder,
}

impl Image3DShape {
    pub const ALL: [Self; 5] = [
        Self::Sphere,
        Self::Cube,
        Self::Plane,
        Self::Cylinder,
        Self::EnvSphere,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::EnvSphere => "360° ENV",
            Self::Sphere => "SPHERE",
            Self::Cube => "CUBE",
            Self::Plane => "PLANE",
            Self::Cylinder => "CYLINDER",
        }
    }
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
    pub shape_3d: Image3DShape,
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
    pub hdr_dragging: bool,
    pub hdr_refine_timer: f32,
    pub sphere_dirty: bool,
    pub nav_preset: NavPreset3D,
    pub folder_images: Vec<std::path::PathBuf>,
    pub folder_idx: usize,
    pub folder_search_open: bool,
    pub folder_search_query: String,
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
            shape_3d: Image3DShape::Sphere,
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
            hdr_dragging: false,
            hdr_refine_timer: 0.0,
            sphere_dirty: true,
            nav_preset: NavPreset3D::Blender,
            folder_images: Vec::new(),
            folder_idx: 0,
            folder_search_open: false,
            folder_search_query: String::new(),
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
        self.zoom_spring.target = target_zoom.clamp(0.05, 512.0);
    }
}

#[derive(Clone)]
struct CachedSvgViewport {
    tex: TextureHandle,
    img_rect: Rect,
    vis_rect: Rect,
    rotation: u8,
    raster_zoom: f32,
    is_draft: bool,
}

struct SvgRenderJob {
    tree: std::sync::Arc<resvg::usvg::Tree>,
    vb_w: f32,
    vb_h: f32,
    base_size: Vec2,
    img_rect: Rect,
    raster_rect: Rect,
    rotation: u8,
    zoom: f32,
    px_w: u32,
    px_h: u32,
    is_draft: bool,
}

struct SvgRenderResult {
    rgba_premul: Vec<u8>,
    px_w: u32,
    px_h: u32,
    img_rect: Rect,
    vis_rect: Rect,
    rotation: u8,
    raster_zoom: f32,
    is_draft: bool,
}

#[derive(Clone)]
struct SvgAsyncState {
    cached: Option<CachedSvgViewport>,
    pending_job: std::sync::Arc<std::sync::Mutex<Option<SvgRenderJob>>>,
    worker_busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    result_slot: std::sync::Arc<std::sync::Mutex<Option<SvgRenderResult>>>,
    settle_deadline: Option<std::time::Instant>,
    last_req_img_rect: Rect,
    last_req_vis_rect: Rect,
    last_req_rotation: u8,
    last_req_is_draft: bool,
    has_requested: bool,
}

impl Default for SvgAsyncState {
    fn default() -> Self {
        Self {
            cached: None,
            pending_job: std::sync::Arc::new(std::sync::Mutex::new(None)),
            worker_busy: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            result_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            settle_deadline: None,
            last_req_img_rect: Rect::NOTHING,
            last_req_vis_rect: Rect::NOTHING,
            last_req_rotation: 255,
            last_req_is_draft: true,
            has_requested: false,
        }
    }
}

fn tree_has_filters_or_masks(group: &resvg::usvg::Group) -> bool {
    if !group.filters().is_empty() || group.mask().is_some() {
        return true;
    }
    for child in group.children() {
        if let resvg::usvg::Node::Group(g) = child {
            if tree_has_filters_or_masks(g) {
                return true;
            }
        }
    }
    false
}

fn spawn_svg_worker_if_idle(state: &SvgAsyncState, ctx: &egui::Context) {
    use std::sync::atomic::Ordering;
    if state
        .worker_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    let pending_job = std::sync::Arc::clone(&state.pending_job);
    let worker_busy = std::sync::Arc::clone(&state.worker_busy);
    let result_slot = std::sync::Arc::clone(&state.result_slot);
    let ctx_clone = ctx.clone();

    std::thread::spawn(move || {
        let max_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, 8);

        loop {
            let job = pending_job.lock().ok().and_then(|mut g| g.take());
            let Some(job) = job else {
                worker_busy.store(false, Ordering::SeqCst);
                // Re-check in case a job landed right before clearing worker_busy
                let has_more = pending_job.lock().map(|g| g.is_some()).unwrap_or(false);
                if has_more
                    && worker_busy
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                {
                    continue;
                }
                break;
            };

            let w = job.px_w as usize;
            let h = job.px_h as usize;
            let total_bytes = w.saturating_mul(h).saturating_mul(4);
            if total_bytes == 0 || w == 0 || h == 0 {
                continue;
            }

            let eff_ppp_x = job.px_w as f32 / job.raster_rect.width().max(1.0);
            let eff_ppp_y = job.px_h as f32 / job.raster_rect.height().max(1.0);

            let mut tf = tiny_skia::Transform::identity();
            match job.rotation % 4 {
                1 => {
                    tf = tf.post_rotate(90.0).post_translate(job.vb_h, 0.0);
                }
                2 => {
                    tf = tf.post_rotate(180.0).post_translate(job.vb_w, job.vb_h);
                }
                3 => {
                    tf = tf.post_rotate(270.0).post_translate(0.0, job.vb_w);
                }
                _ => {}
            }
            let sx = (job.img_rect.width() / job.base_size.x.max(1.0)) * eff_ppp_x;
            let sy = (job.img_rect.height() / job.base_size.y.max(1.0)) * eff_ppp_y;
            let tx = (job.img_rect.left() - job.raster_rect.left()) * eff_ppp_x;
            let ty = (job.img_rect.top() - job.raster_rect.top()) * eff_ppp_y;
            tf = tf.post_scale(sx, sy).post_translate(tx, ty);

            let mut rgba_premul = vec![0u8; total_bytes];
            let use_bands = max_threads >= 2
                && h >= 256
                && !tree_has_filters_or_masks(job.tree.root());

            if use_bands {
                let n_bands = max_threads.min(h / 64).max(1);
                let band_h = (h + n_bands - 1) / n_bands;
                let stride = w * 4;
                let tree_ref = &job.tree;
                std::thread::scope(|s| {
                    for (bi, slice) in rgba_premul.chunks_mut(stride * band_h).enumerate() {
                        let y0 = (bi * band_h) as f32;
                        let this_h = (slice.len() / stride) as u32;
                        if this_h == 0 {
                            continue;
                        }
                        let band_tf = tf.post_translate(0.0, -y0);
                        s.spawn(move || {
                            if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(slice, job.px_w, this_h) {
                                resvg::render(tree_ref, band_tf, &mut pm);
                            }
                        });
                    }
                });
            } else if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(&mut rgba_premul, job.px_w, job.px_h) {
                resvg::render(&job.tree, tf, &mut pm);
            }

            // Always publish finished frames immediately so the user sees crisp progress right away;
            // if a newer job arrived while rendering, the loop will immediately render it next.
            if let Ok(mut slot) = result_slot.lock() {
                *slot = Some(SvgRenderResult {
                    rgba_premul,
                    px_w: job.px_w,
                    px_h: job.px_h,
                    img_rect: job.img_rect,
                    vis_rect: job.raster_rect,
                    rotation: job.rotation,
                    raster_zoom: job.zoom,
                    is_draft: job.is_draft,
                });
            }
            ctx_clone.request_repaint();
        }
    });
}

#[derive(Clone)]
struct CachedHdrPreview {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

/// Render the interactive 2D / 3D Image & True Vector SVG Viewer inside the central canvas.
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
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.033);

    // 1. Advance animated GIF / WebP / AVIF / ANI playback
    if img.is_animated() && opts.playing {
        let dt_ms = dt * 1000.0;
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

    // 2. Fast 120fps HDR / EXR tonemapping pipeline:
    //    - During live slider dragging OR in 3D view, tonemap the fast downsampled preview (<0.4ms)
    //    - Automatically refine full-res once the user stops dragging for 140ms
    let hdr_prev_key = egui::Id::new(("ufo_hdr_prev", img.width, img.height, ui.id()));
    if opts.hdr_dirty {
        if let Some((pw, ph, ref prev_hdr)) = img.hdr_preview_rgb {
            if opts.hdr_dragging || opts.is_3d_view {
                let mapped = tonemap_hdr_rgba(
                    prev_hdr,
                    opts.exposure_ev,
                    opts.gamma,
                    opts.tonemap,
                    opts.channel,
                );
                // Upload fast preview texture immediately so EV/Gamma/ACES/R/G/B are 120fps smooth
                if !opts.is_3d_view {
                    let (rw, rh, rotated_opt) =
                        rotate_rgba_cow(&mapped, pw, ph, opts.rotation_steps);
                    let pixels_ref = rotated_opt.as_deref().unwrap_or(&mapped);
                    let ci =
                        ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], pixels_ref);
                    let handle = ui.ctx().load_texture(
                        format!("ufo_hdr_prev_{}x{}", rw, rh),
                        ci,
                        TextureOptions::LINEAR,
                    );
                    *tex_2d = Some(handle);
                }
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        hdr_prev_key,
                        CachedHdrPreview {
                            w: pw,
                            h: ph,
                            rgba: mapped,
                        },
                    );
                });
                opts.hdr_dirty = false;
                opts.sphere_dirty = true;
                opts.hdr_refine_timer = 0.14;
                ui.ctx().request_repaint();
            } else {
                // Full-res fast LUT tonemap on button click (ACES/Reinhard/R/G/B) when not dragging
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
                ui.ctx().data_mut(|d| d.remove::<CachedHdrPreview>(hdr_prev_key));
                opts.hdr_dirty = false;
                opts.hdr_refine_timer = 0.0;
                opts.texture_dirty = true;
                opts.sphere_dirty = true;
            }
        } else {
            // Small HDR image (<= 1024px): full-res LUT tonemap is already <0.5ms!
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
            opts.hdr_refine_timer = 0.0;
            opts.texture_dirty = true;
            opts.sphere_dirty = true;
        }
    } else if opts.hdr_refine_timer > 0.0 && !opts.hdr_dragging && !opts.is_3d_view {
        opts.hdr_refine_timer -= dt;
        if opts.hdr_refine_timer <= 0.0 {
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
                opts.texture_dirty = true;
            }
            ui.ctx().data_mut(|d| d.remove::<CachedHdrPreview>(hdr_prev_key));
        } else {
            ui.ctx().request_repaint();
        }
    }
    // Reset dragging flag at end of check (sidebar sets it true while slider is actively dragged)
    opts.hdr_dragging = false;

    // 3. Upload 2D texture when dirty or missing (avoiding unnecessary clone when rotation == 0)
    if opts.texture_dirty || tex_2d.is_none() {
        if let Some(rgba) = img.current_rgba(opts.current_frame) {
            let (rw, rh, rotated_opt) =
                rotate_rgba_cow(rgba, img.width, img.height, opts.rotation_steps);
            let pixels_ref = rotated_opt.as_deref().unwrap_or(rgba);
            let ci = ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], pixels_ref);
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
                .stroke(Stroke::new(1.0_f32, p.border_strong))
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
            Stroke::new(1.0_f32, p.border_subtle),
            StrokeKind::Inside,
        );
    }

    if opts.is_3d_view {
        let cached_prev: Option<CachedHdrPreview> =
            ui.ctx().data(|d| d.get_temp(hdr_prev_key));
        render_3d_viewport(
            ui,
            &painter,
            canvas_rect,
            &resp,
            img,
            cached_prev.as_ref(),
            opts,
            tex_3d,
            fullscreen,
            p,
        );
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

    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.033);

    // For true vector SVGs, use the logical viewBox dimensions so Fit/Fill/Zoom stay resolution-independent!
    let base_size = if let Some((vb_w, vb_h)) = img.svg_viewbox {
        if opts.rotation_steps % 2 == 1 {
            Vec2::new(vb_h.max(1.0), vb_w.max(1.0))
        } else {
            Vec2::new(vb_w.max(1.0), vb_h.max(1.0))
        }
    } else {
        // Use logical image dimensions (respecting rotation) even if HDR preview texture is smaller
        let (lw, lh) = if opts.rotation_steps % 2 == 1 {
            (img.height as f32, img.width as f32)
        } else {
            (img.width as f32, img.height as f32)
        };
        Vec2::new(lw.max(1.0), lh.max(1.0))
    };

    let pad = if fullscreen { 0.0 } else { 24.0 };
    let fit_w = (canvas_rect.width() - pad * 2.0).max(32.0);
    let fit_h = (canvas_rect.height() - pad * 2.0).max(32.0);
    let fit_scale = (fit_w / base_size.x).min(fit_h / base_size.y);
    let fill_scale = (fit_w / base_size.x).max(fit_h / base_size.y);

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

    // Handle native Touchpad pinch-to-zoom, two-finger scroll pan & mouse-wheel zoom toward cursor
    if resp.hovered() {
        let (zoom_d, scroll_delta, shift_held) = ui
            .ctx()
            .input(|i| (i.zoom_delta(), i.smooth_scroll_delta, i.modifiers.shift));
        if (zoom_d - 1.0).abs() > 0.001 {
            let old_target = opts.zoom_spring.target.max(0.001);
            let max_z = (fit_scale * 128.0).max(256.0);
            let new_target = (old_target * zoom_d).clamp(0.05, max_z);
            opts.scale_mode = ImageScaleMode::Free;
            opts.zoom_spring.target = new_target;

            if let Some(pointer) = resp.hover_pos() {
                let rel = pointer - (canvas_rect.center() + opts.pan_spring.target());
                let ratio = new_target / old_target;
                let new_pan = opts.pan_spring.target() - rel * (ratio - 1.0);
                opts.pan_spring.set_target(new_pan);
            }
            ui.ctx().request_repaint();
        } else if scroll_delta.x.abs() > 0.1 || (shift_held && scroll_delta.y.abs() > 0.1) {
            // Touchpad two-finger pan or Shift+Scroll pan
            opts.scale_mode = ImageScaleMode::Free;
            let next_pan = opts.pan_spring.target() + scroll_delta * 1.15;
            opts.pan_spring.set_target(next_pan);
            ui.ctx().request_repaint();
        } else if scroll_delta.y.abs() > 0.1 {
            let factor = (1.0 + scroll_delta.y * 0.0022).clamp(0.70, 1.45);
            let old_target = opts.zoom_spring.target.max(0.001);
            let max_z = (fit_scale * 128.0).max(256.0);
            let new_target = (old_target * factor).clamp(0.05, max_z);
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

    // Handle 1:1 locked drag pan (Left-Click, Middle-Click scroll-wheel hold, or Alt+Left-Click) + inertial fling
    let img_dragged = resp.dragged_by(egui::PointerButton::Primary)
        || resp.dragged_by(egui::PointerButton::Middle);
    let img_stopped = resp.drag_stopped_by(egui::PointerButton::Primary)
        || resp.drag_stopped_by(egui::PointerButton::Middle);
    if img_dragged {
        let delta = resp.drag_delta();
        opts.scale_mode = ImageScaleMode::Free;
        let next_pan = opts.pan_spring.value() + delta;
        opts.pan_spring.snap(next_pan);
        let inst_vel = delta / dt;
        opts.drag_vel = opts.drag_vel * 0.55 + inst_vel * 0.45;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        ui.ctx().request_repaint();
    } else if img_stopped {
        let fling = opts.drag_vel * 0.075;
        let clamped_fling = Vec2::new(fling.x.clamp(-340.0, 340.0), fling.y.clamp(-340.0, 340.0));
        let target = opts.pan_spring.value() + clamped_fling;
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

    let draw_size = base_size * opts.zoom;
    let center = canvas_rect.center() + opts.pan;
    let img_rect = Rect::from_center_size(center, draw_size);

    // Draw GPU-accelerated transparency checkerboard ONLY when Grid toggle is ON
    if opts.checkerboard && img.has_alpha {
        paint_checkerboard(ui.ctx(), painter, img_rect.intersect(canvas_rect), 12.0);
    }

    // True Infinite-Resolution Async Vector SVG Rendering (120fps Interactive + Full Hi-DPI Background Refine):
    // All resvg CPU rasterization runs off the UI thread in a single latest-wins worker so opening,
    // panning, and zooming stay completely smooth and settle at full physical pixel sharpness (up to 3200px).
    let mut drew_live_svg = false;
    if let (Some(ref tree), Some((vb_w, vb_h))) = (&img.svg_tree, img.svg_viewbox) {
        let vis_rect = img_rect.intersect(canvas_rect);
        if vis_rect.width() > 2.0 && vis_rect.height() > 2.0 {
            let cache_key = egui::Id::new((
                "ufo_svg_async_vp",
                std::sync::Arc::as_ptr(tree) as usize,
                ui.id(),
            ));
            let mut state: SvgAsyncState = ui.ctx().data(|d| d.get_temp(cache_key)).unwrap_or_default();

            // 1. Upload any freshly finished background render (reusing GPU TextureHandle to avoid churn!)
            let completed = state.result_slot.lock().ok().and_then(|mut g| g.take());
            if let Some(res) = completed {
                let ci = ColorImage::from_rgba_premultiplied(
                    [res.px_w as usize, res.px_h as usize],
                    &res.rgba_premul,
                );
                let handle = if let Some(mut old) = state.cached.take() {
                    old.tex.set(ci, TextureOptions::LINEAR);
                    old.tex
                } else {
                    ui.ctx().load_texture(
                        format!("ufo_svg_vp_{:?}", ui.id()),
                        ci,
                        TextureOptions::LINEAR,
                    )
                };
                state.cached = Some(CachedSvgViewport {
                    tex: handle,
                    img_rect: res.img_rect,
                    vis_rect: res.vis_rect,
                    rotation: res.rotation,
                    raster_zoom: res.raster_zoom,
                    is_draft: res.is_draft,
                });
            }

            let spring_nearly_done = (opts.zoom_spring.target - opts.zoom_spring.value).abs()
                <= opts.zoom_spring.target.abs().max(0.001) * 0.015
                && (opts.pan_spring.target() - opts.pan_spring.value()).length() <= 3.0;
            let is_interacting = img_dragged || ((moving_z || moving_p) && !spring_nearly_done);
            let now = std::time::Instant::now();

            // Tight overscan (6% around visible viewport, clamped to img_rect) for fast parallel refresh
            let pad_x = (canvas_rect.width() * 0.06).max(16.0);
            let pad_y = (canvas_rect.height() * 0.06).max(16.0);
            let raster_rect = vis_rect.expand2(Vec2::new(pad_x, pad_y)).intersect(img_rect);

            let geom_changed = match state.cached {
                Some(ref c) => {
                    c.rotation != opts.rotation_steps
                        || (c.img_rect.width() - img_rect.width()).abs() > 2.5
                        || (c.img_rect.height() - img_rect.height()).abs() > 2.5
                        || (c.vis_rect.min - vis_rect.min).length() > 2.5
                        || (c.vis_rect.max - vis_rect.max).length() > 2.5
                }
                None => true,
            };

            let req_changed = !state.has_requested
                || state.last_req_rotation != opts.rotation_steps
                || (state.last_req_img_rect.width() - img_rect.width()).abs() > 3.0
                || (state.last_req_img_rect.height() - img_rect.height()).abs() > 3.0
                || (state.last_req_vis_rect.min - raster_rect.min).length() > 3.0
                || (state.last_req_vis_rect.max - raster_rect.max).length() > 3.0;

            let uncovered = match state.cached {
                Some(ref c)
                    if c.rotation == opts.rotation_steps
                        && c.img_rect.width() > 1.0
                        && c.img_rect.height() > 1.0 =>
                {
                    let u0 = (c.vis_rect.left() - c.img_rect.left()) / c.img_rect.width();
                    let v0 = (c.vis_rect.top() - c.img_rect.top()) / c.img_rect.height();
                    let u1 = (c.vis_rect.right() - c.img_rect.left()) / c.img_rect.width();
                    let v1 = (c.vis_rect.bottom() - c.img_rect.top()) / c.img_rect.height();
                    let m_left = img_rect.left() + u0 * img_rect.width();
                    let m_top = img_rect.top() + v0 * img_rect.height();
                    let m_right = img_rect.left() + u1 * img_rect.width();
                    let m_bottom = img_rect.top() + v1 * img_rect.height();
                    vis_rect.left() < m_left - 20.0
                        || vis_rect.top() < m_top - 20.0
                        || vis_rect.right() > m_right + 20.0
                        || vis_rect.bottom() > m_bottom + 20.0
                }
                _ => true,
            };

            let zoom_ratio = match state.cached {
                Some(ref c) => (opts.zoom / c.raster_zoom.max(0.0001)).max(0.0001),
                None => 10.0,
            };
            let lod_jumped = zoom_ratio >= 1.8 || zoom_ratio <= 0.55;

            // 2. Decide whether to enqueue an off-thread draft or crisp native Hi-DPI render
            let mut enqueue_mode: Option<bool> = None; // Some(true) = draft, Some(false) = full crisp
            if state.cached.is_none() {
                if req_changed {
                    enqueue_mode = Some(false);
                }
            } else if state.cached.as_ref().map(|c| c.rotation != opts.rotation_steps).unwrap_or(false) {
                if req_changed || state.last_req_is_draft {
                    enqueue_mode = Some(false);
                }
            } else if is_interacting {
                // Keep UI 100% locked at 120 FPS; quick 25ms settle after active motion stops
                state.settle_deadline = Some(now + std::time::Duration::from_millis(25));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(35));
                if (uncovered || lod_jumped) && req_changed {
                    enqueue_mode = Some(true);
                }
            } else if geom_changed || state.cached.as_ref().map(|c| c.is_draft).unwrap_or(false) {
                match state.settle_deadline {
                    Some(deadline) if now < deadline => {
                        ui.ctx().request_repaint_after(deadline.saturating_duration_since(now));
                    }
                    _ => {
                        state.settle_deadline = None;
                        if req_changed || state.last_req_is_draft {
                            enqueue_mode = Some(false);
                        }
                    }
                }
            } else {
                state.settle_deadline = None;
            }

            if let Some(is_draft) = enqueue_mode {
                let ppp = ui.ctx().pixels_per_point().clamp(1.0, 2.25);
                // Native crispness up to 2048px rendered in parallel horizontal bands (fast + sharp!)
                let max_side = if is_draft { 960.0f32 } else { 2048.0f32 };
                let raw_w = (raster_rect.width() * ppp).max(2.0);
                let raw_h = (raster_rect.height() * ppp).max(2.0);
                let cap = (max_side / raw_w.max(raw_h)).min(1.0);
                let px_w = (raw_w * cap).ceil().clamp(2.0, max_side) as u32;
                let px_h = (raw_h * cap).ceil().clamp(2.0, max_side) as u32;

                if let Ok(mut pending) = state.pending_job.lock() {
                    *pending = Some(SvgRenderJob {
                        tree: std::sync::Arc::clone(tree),
                        vb_w,
                        vb_h,
                        base_size,
                        img_rect,
                        raster_rect,
                        rotation: opts.rotation_steps,
                        zoom: opts.zoom,
                        px_w,
                        px_h,
                        is_draft,
                    });
                }
                state.has_requested = true;
                state.last_req_img_rect = img_rect;
                state.last_req_vis_rect = raster_rect;
                state.last_req_rotation = opts.rotation_steps;
                state.last_req_is_draft = is_draft;
                spawn_svg_worker_if_idle(&state, ui.ctx());
            }

            // 3. Draw the latest cached crisp vector patch seamlessly (never blocks!)
            if let Some(ref entry) = state.cached {
                if entry.rotation == opts.rotation_steps
                    && entry.img_rect.width() > 1.0
                    && entry.img_rect.height() > 1.0
                {
                    let mapped = if !geom_changed {
                        entry.vis_rect
                    } else {
                        let u0 = (entry.vis_rect.left() - entry.img_rect.left()) / entry.img_rect.width();
                        let v0 = (entry.vis_rect.top() - entry.img_rect.top()) / entry.img_rect.height();
                        let u1 = (entry.vis_rect.right() - entry.img_rect.left()) / entry.img_rect.width();
                        let v1 = (entry.vis_rect.bottom() - entry.img_rect.top()) / entry.img_rect.height();
                        Rect::from_min_max(
                            Pos2::new(
                                img_rect.left() + u0 * img_rect.width(),
                                img_rect.top() + v0 * img_rect.height(),
                            ),
                            Pos2::new(
                                img_rect.left() + u1 * img_rect.width(),
                                img_rect.top() + v1 * img_rect.height(),
                            ),
                        )
                    };
                    painter.image(
                        entry.tex.id(),
                        mapped,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    drew_live_svg = true;
                }
            }

            ui.ctx().data_mut(|d| d.insert_temp(cache_key, state));
        }
    }

    if !drew_live_svg {
        // When zoomed into individual pixels (>=6x), use crisp Nearest-Neighbor filtering like Figma!
        let draw_id = if opts.zoom >= 6.0 && img.svg_tree.is_none() {
            let near_key = egui::Id::new(("ufo_near_tex", tex.id(), opts.rotation_steps, opts.current_frame));
            let near_tex: Option<TextureHandle> = ui.ctx().data(|d| d.get_temp(near_key));
            if let Some(nt) = near_tex {
                nt.id()
            } else if let Some(rgba) = img.current_rgba(opts.current_frame) {
                let (rw, rh, rot_opt) = rotate_rgba_cow(rgba, img.width, img.height, opts.rotation_steps);
                let pixels = rot_opt.as_deref().unwrap_or(rgba);
                let ci = ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], pixels);
                let nt = ui.ctx().load_texture(
                    format!("ufo_near_{}_{}x{}", opts.current_frame, rw, rh),
                    ci,
                    TextureOptions::NEAREST,
                );
                let id = nt.id();
                ui.ctx().data_mut(|d| d.insert_temp(near_key, nt));
                id
            } else {
                tex.id()
            }
        } else {
            tex.id()
        };
        painter.image(
            draw_id,
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    // Figma-style Pixel Grid overlay when zoomed in hard (hidden when Grid toggle is OFF)
    if opts.checkerboard && opts.zoom >= 8.0 {
        let vis = img_rect.intersect(canvas_rect);
        if vis.width() > 2.0 && vis.height() > 2.0 {
            let step = opts.zoom;
            let alpha = (((opts.zoom - 8.0) / 10.0).clamp(0.0, 1.0) * 62.0) as u8;
            if alpha > 4 {
                let grid_col = Color32::from_rgba_unmultiplied(150, 150, 160, alpha);
                let stroke = Stroke::new(1.0_f32, grid_col);
                let x_start_idx = ((vis.left() - img_rect.left()) / step).floor().max(0.0) as i32;
                let x_end_idx = ((vis.right() - img_rect.left()) / step).ceil().max(0.0) as i32;
                let y_start_idx = ((vis.top() - img_rect.top()) / step).floor().max(0.0) as i32;
                let y_end_idx = ((vis.bottom() - img_rect.top()) / step).ceil().max(0.0) as i32;
                if (x_end_idx - x_start_idx) <= 420 && (y_end_idx - y_start_idx) <= 420 {
                    for ix in x_start_idx..=x_end_idx {
                        let x = img_rect.left() + ix as f32 * step;
                        if x >= vis.left() && x <= vis.right() {
                            painter.line_segment(
                                [Pos2::new(x, vis.top()), Pos2::new(x, vis.bottom())],
                                stroke,
                            );
                        }
                    }
                    for iy in y_start_idx..=y_end_idx {
                        let y = img_rect.top() + iy as f32 * step;
                        if y >= vis.top() && y <= vis.bottom() {
                            painter.line_segment(
                                [Pos2::new(vis.left(), y), Pos2::new(vis.right(), y)],
                                stroke,
                            );
                        }
                    }
                }
            }
        }
    }

    // Pixel inspector on hover (no outer border around image)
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
    cached_hdr_prev: Option<&CachedHdrPreview>,
    opts: &mut ImageViewOptions,
    tex_3d: &mut Option<TextureHandle>,
    fullscreen: bool,
    p: &Palette,
) {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.033);

    // Unified 3D / HDRI 360° Navigation Presets (Blender, Godot Orbit/Fly, Maya, C4D, CAD, Touchpad)
    let lmb = resp.dragged_by(egui::PointerButton::Primary);
    let rmb = resp.dragged_by(egui::PointerButton::Secondary);
    let mmb = resp.dragged_by(egui::PointerButton::Middle);
    let wants_kb = ui.ctx().wants_keyboard_input();
    let (shift, ctrl, alt, k1, k2, k3, w_down, s_down, a_down, d_down, sp_down, q_down, e_down) =
        ui.ctx().input(|i| {
            (
                i.modifiers.shift,
                i.modifiers.ctrl || i.modifiers.command,
                i.modifiers.alt,
                i.key_down(egui::Key::Num1),
                i.key_down(egui::Key::Num2),
                i.key_down(egui::Key::Num3),
                i.key_down(egui::Key::W),
                i.key_down(egui::Key::S),
                i.key_down(egui::Key::A),
                i.key_down(egui::Key::D),
                i.key_down(egui::Key::Space),
                i.key_down(egui::Key::Q),
                i.key_down(egui::Key::E),
            )
        });

    let drag_action = resolve_nav_drag_action(
        opts.nav_preset,
        lmb,
        rmb,
        mmb,
        shift,
        ctrl,
        alt,
        k1,
        k2,
        k3,
    );
    match drag_action {
        NavDragAction::Orbit | NavDragAction::Pan => {
            let delta = resp.drag_delta();
            if delta.length_sq() > 0.0 {
                let next_yaw = opts.yaw_spring.value - delta.x * 0.0068;
                let next_pitch = (opts.pitch_spring.value + delta.y * 0.0068).clamp(-1.48, 1.48);
                opts.yaw_spring.snap(next_yaw);
                opts.pitch_spring.snap(next_pitch);
                opts.yaw = next_yaw;
                opts.pitch = next_pitch;
                opts.sphere_dirty = true;
            }
        }
        NavDragAction::Zoom | NavDragAction::ReverseZoom => {
            let delta = resp.drag_delta();
            let sign = if drag_action == NavDragAction::ReverseZoom { -1.0 } else { 1.0 };
            if delta.y.abs() > 0.01 {
                opts.fov_spring.target =
                    (opts.fov_spring.target + sign * delta.y * 0.25).clamp(25.0, 120.0);
                opts.sphere_dirty = true;
            }
        }
        NavDragAction::None => {}
    }

    // Fly Navigation in 3D / HDRI 360° view: strictly scoped to GodotFly preset so it never fights other presets
    let fly_allowed = !wants_kb
        && (resp.hovered() || rmb)
        && opts.nav_preset == NavPreset3D::GodotFly;
    if fly_allowed {
        let boost = if shift { 2.2 } else { 1.0 };
        let yaw_step = ((if d_down { 1.0_f32 } else { 0.0 }) - (if a_down { 1.0_f32 } else { 0.0 }))
            * 1.45 * boost * dt;
        let pitch_step = ((if sp_down || e_down { 1.0_f32 } else { 0.0 })
            - (if ctrl || q_down { 1.0_f32 } else { 0.0 }))
            * 1.25 * boost * dt;
        let fov_step = ((if s_down { 1.0_f32 } else { 0.0 }) - (if w_down { 1.0_f32 } else { 0.0 }))
            * 42.0 * boost * dt;
        if yaw_step.abs() > 0.0 || pitch_step.abs() > 0.0 || fov_step.abs() > 0.0 {
            let next_yaw = opts.yaw_spring.value + yaw_step;
            let next_pitch = (opts.pitch_spring.value - pitch_step).clamp(-1.48, 1.48);
            opts.yaw_spring.snap(next_yaw);
            opts.pitch_spring.snap(next_pitch);
            opts.yaw = next_yaw;
            opts.pitch = next_pitch;
            if fov_step.abs() > 0.0 {
                opts.fov_spring.target = (opts.fov_spring.target + fov_step).clamp(25.0, 120.0);
            }
            opts.sphere_dirty = true;
            ui.ctx().request_repaint();
        }
    }

    // Scroll / Touchpad two-finger & pinch to adjust 3D FOV or orbit smoothly (never fight active drag)
    if resp.hovered() && drag_action == NavDragAction::None {
        let (zoom_d, smooth_scroll) = ui.ctx().input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
        if (zoom_d - 1.0).abs() > 0.001 {
            opts.fov_spring.target = (opts.fov_spring.target / zoom_d).clamp(25.0, 120.0);
            opts.sphere_dirty = true;
        } else if opts.nav_preset == NavPreset3D::Touchpad && smooth_scroll.x.abs() > 0.1 {
            let next_yaw = opts.yaw_spring.value - smooth_scroll.x * 0.0055;
            let next_pitch = (opts.pitch_spring.value + smooth_scroll.y * 0.0055).clamp(-1.48, 1.48);
            opts.yaw_spring.snap(next_yaw);
            opts.pitch_spring.snap(next_pitch);
            opts.yaw = next_yaw;
            opts.pitch = next_pitch;
            opts.sphere_dirty = true;
        } else if smooth_scroll.y.abs() > 0.1 {
            let rev = if opts.nav_preset == NavPreset3D::Creo { -1.0 } else { 1.0 };
            opts.fov_spring.target =
                (opts.fov_spring.target - rev * smooth_scroll.y * 0.09).clamp(25.0, 120.0);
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
        let src_pair: Option<(&[u8], u32, u32)> = if let Some(prev) = cached_hdr_prev {
            Some((prev.rgba.as_slice(), prev.w, prev.h))
        } else {
            img.current_rgba(opts.current_frame)
                .map(|r| (r, img.width, img.height))
        };
        if let Some((src_rgba, sw, sh)) = src_pair {
            let aspect = (canvas_rect.width() / canvas_rect.height().max(1.0)).clamp(0.5, 3.0);
            let out_h = 380usize;
            let out_w = ((out_h as f32 * aspect) as usize).clamp(320, 760);
            let pixels = match opts.shape_3d {
                Image3DShape::EnvSphere => render_3d_equirectangular(
                    src_rgba,
                    sw,
                    sh,
                    out_w,
                    out_h,
                    opts.yaw,
                    opts.pitch,
                    opts.fov_deg,
                ),
                shape => render_3d_primitive_texture(
                    src_rgba,
                    sw,
                    sh,
                    out_w,
                    out_h,
                    opts.yaw,
                    opts.pitch,
                    opts.fov_deg,
                    shape,
                    p.bg_canvas,
                ),
            };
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

    // Sleek minimal HUD badge in top-left of 3D viewport (auto-sized & readable in both Light & Dark modes)
    let yaw_deg = opts.yaw.to_degrees().rem_euclid(360.0);
    let pitch_deg = opts.pitch.to_degrees();
    let hud_text = format!(
        "3D {}  //  YAW {:.0}°  PITCH {:+.0}°  FOV {:.0}°  ·  {}",
        opts.shape_3d.label(), yaw_deg, pitch_deg, opts.fov_deg, opts.nav_preset.short_hint()
    );
    let max_pill_w = (canvas_rect.width() - 28.0).max(120.0);
    let hud_galley = painter.layout_no_wrap(hud_text, FontId::monospace(10.0), p.text_primary);
    let pill_w = (hud_galley.size().x + 26.0).min(max_pill_w);
    let hud_rect = Rect::from_min_size(
        Pos2::new(canvas_rect.left() + 14.0, canvas_rect.top() + 14.0),
        Vec2::new(pill_w, 26.0),
    );
    let pill_bg = Color32::from_rgba_unmultiplied(
        p.bg_surface.r(),
        p.bg_surface.g(),
        p.bg_surface.b(),
        232,
    );
    painter.rect_filled(hud_rect, CornerRadius::same(13), pill_bg);
    painter.rect_stroke(
        hud_rect,
        CornerRadius::same(13),
        Stroke::new(1.0_f32, p.border_strong),
        StrokeKind::Inside,
    );
    let clipped = painter.with_clip_rect(hud_rect.shrink2(Vec2::new(10.0, 2.0)));
    clipped.galley(
        Pos2::new(
            hud_rect.left() + 13.0,
            hud_rect.center().y - hud_galley.size().y * 0.5,
        ),
        hud_galley,
        p.text_primary,
    );
}

/// GPU-accelerated 1-quad tiled checkerboard (replaces CPU per-tile loop for 120–240fps rendering).
fn paint_checkerboard(ctx: &egui::Context, painter: &egui::Painter, rect: Rect, tile: f32) {
    if rect.width() <= 0.5 || rect.height() <= 0.5 {
        return;
    }
    let key = egui::Id::new("ufo_gpu_checkerboard_2x2");
    let tex: TextureHandle = ctx
        .data(|d| d.get_temp::<TextureHandle>(key))
        .unwrap_or_else(|| {
            let c1 = Color32::from_rgb(0x22, 0x22, 0x26);
            let c2 = Color32::from_rgb(0x32, 0x32, 0x38);
            let ci = ColorImage {
                size: [2, 2],
                pixels: vec![c1, c2, c2, c1],
            };
            let handle = ctx.load_texture(
                "ufo_checkerboard_tile",
                ci,
                TextureOptions {
                    magnification: TextureFilter::Nearest,
                    minification: TextureFilter::Nearest,
                    wrap_mode: TextureWrapMode::Repeat,
                    ..Default::default()
                },
            );
            ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
            handle
        });
    let uv = Rect::from_min_max(
        Pos2::ZERO,
        Pos2::new(rect.width() / (tile * 2.0), rect.height() / (tile * 2.0)),
    );
    painter.image(tex.id(), rect, uv, Color32::WHITE);
}

/// Zero-copy when rotation_steps == 0; rotates RGBA buffer only when rotated 90/180/270 deg.
fn rotate_rgba_cow(src: &[u8], w: u32, h: u32, steps: u8) -> (u32, u32, Option<Vec<u8>>) {
    let steps = steps % 4;
    if steps == 0 {
        return (w, h, None);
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
    (dw as u32, dh as u32, Some(dst))
}

/// Fast studio-lit raytracer projecting any 2D texture onto a 3D Sphere, Cube, Plane, or Cylinder.
#[allow(clippy::too_many_arguments)]
fn render_3d_primitive_texture(
    src: &[u8],
    sw: u32,
    sh: u32,
    out_w: usize,
    out_h: usize,
    yaw: f32,
    pitch: f32,
    fov_deg: f32,
    shape: Image3DShape,
    bg: Color32,
) -> Vec<u8> {
    let mut out = vec![0u8; out_w * out_h * 4];
    if sw == 0 || sh == 0 || src.len() < (sw as usize * sh as usize * 4) {
        return out;
    }
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let dist = 2.65f32;
    let cam_pos = [dist * cp * sy, dist * sp, dist * cp * cy];
    let fwd = [-cp * sy, -sp, -cp * cy];
    let right = [cy, 0.0, -sy];
    let up = [
        right[1] * fwd[2] - right[2] * fwd[1],
        right[2] * fwd[0] - right[0] * fwd[2],
        right[0] * fwd[1] - right[1] * fwd[0],
    ];
    let half_tan = (fov_deg.clamp(25.0, 120.0).to_radians() * 0.5).tan();
    let aspect = out_w as f32 / out_h.max(1) as f32;

    let l1 = {
        let v = [0.55f32, 0.80, 0.65];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let l2 = {
        let v = [-0.65f32, 0.30, -0.55];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };

    let sample_tex = |u: f32, v: f32| -> [f32; 4] {
        let uu = u.rem_euclid(1.0);
        let vv = v.rem_euclid(1.0);
        let fx = (uu * (sw - 1) as f32).clamp(0.0, (sw - 1) as f32);
        let fy = (vv * (sh - 1) as f32).clamp(0.0, (sh - 1) as f32);
        let x0 = fx as usize;
        let y0 = fy as usize;
        let x1 = (x0 + 1).min(sw as usize - 1);
        let y1 = (y0 + 1).min(sh as usize - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let p = |x: usize, y: usize| -> [f32; 4] {
            let i = (y * sw as usize + x) * 4;
            [src[i] as f32, src[i + 1] as f32, src[i + 2] as f32, src[i + 3] as f32]
        };
        let c00 = p(x0, y0);
        let c10 = p(x1, y0);
        let c01 = p(x0, y1);
        let c11 = p(x1, y1);
        let mut res = [0.0f32; 4];
        for k in 0..4 {
            let a = c00[k] + (c10[k] - c00[k]) * tx;
            let b = c01[k] + (c11[k] - c01[k]) * tx;
            res[k] = a + (b - a) * ty;
        }
        res
    };

    for py in 0..out_h {
        let ndc_y = 1.0 - 2.0 * (py as f32 + 0.5) / out_h as f32;
        for px in 0..out_w {
            let ndc_x = 2.0 * (px as f32 + 0.5) / out_w as f32 - 1.0;
            let rx = ndc_x * aspect * half_tan;
            let ry = ndc_y * half_tan;
            let rd_raw = [
                fwd[0] + right[0] * rx + up[0] * ry,
                fwd[1] + right[1] * rx + up[1] * ry,
                fwd[2] + right[2] * rx + up[2] * ry,
            ];
            let rl = (rd_raw[0] * rd_raw[0] + rd_raw[1] * rd_raw[1] + rd_raw[2] * rd_raw[2]).sqrt().max(1e-6);
            let rd = [rd_raw[0] / rl, rd_raw[1] / rl, rd_raw[2] / rl];

            let hit: Option<([f32; 3], f32, f32)> = match shape {
                Image3DShape::Sphere | Image3DShape::EnvSphere => {
                    let r = 1.0f32;
                    let b = cam_pos[0] * rd[0] + cam_pos[1] * rd[1] + cam_pos[2] * rd[2];
                    let c = cam_pos[0] * cam_pos[0] + cam_pos[1] * cam_pos[1] + cam_pos[2] * cam_pos[2] - r * r;
                    let disc = b * b - c;
                    if disc >= 0.0 {
                        let t = -b - disc.sqrt();
                        if t > 0.0 {
                            let hp = [cam_pos[0] + rd[0] * t, cam_pos[1] + rd[1] * t, cam_pos[2] + rd[2] * t];
                            let u = 0.5 + hp[0].atan2(hp[2]) / std::f32::consts::TAU;
                            let v = 0.5 - hp[1].clamp(-1.0, 1.0).asin() / std::f32::consts::PI;
                            Some((hp, u, v))
                        } else { None }
                    } else { None }
                }
                Image3DShape::Cube => {
                    let h = 0.78f32;
                    let mut tmin = -1e9f32;
                    let mut tmax = 1e9f32;
                    let mut hit_axis = 0usize;
                    let mut hit_sign = 1.0f32;
                    for a in 0..3 {
                        if rd[a].abs() < 1e-6 {
                            if cam_pos[a].abs() > h { tmin = 1e9; break; }
                        } else {
                            let inv = 1.0 / rd[a];
                            let mut t0 = (-h - cam_pos[a]) * inv;
                            let mut t1 = (h - cam_pos[a]) * inv;
                            let mut s = -1.0;
                            if t0 > t1 { std::mem::swap(&mut t0, &mut t1); s = 1.0; }
                            if t0 > tmin { tmin = t0; hit_axis = a; hit_sign = s; }
                            if t1 < tmax { tmax = t1; }
                        }
                    }
                    if tmax >= tmin && tmin > 0.0 {
                        let hp = [cam_pos[0] + rd[0] * tmin, cam_pos[1] + rd[1] * tmin, cam_pos[2] + rd[2] * tmin];
                        let mut n = [0.0f32; 3];
                        n[hit_axis] = hit_sign;
                        let (u, v) = match hit_axis {
                            0 => (hp[2] / (2.0 * h) + 0.5, 0.5 - hp[1] / (2.0 * h)),
                            1 => (hp[0] / (2.0 * h) + 0.5, hp[2] / (2.0 * h) + 0.5),
                            _ => (hp[0] / (2.0 * h) + 0.5, 0.5 - hp[1] / (2.0 * h)),
                        };
                        Some((n, u, v))
                    } else { None }
                }
                Image3DShape::Plane => {
                    let h = 1.05f32;
                    if rd[2].abs() > 1e-6 {
                        let t = -cam_pos[2] / rd[2];
                        if t > 0.0 {
                            let hx = cam_pos[0] + rd[0] * t;
                            let hy = cam_pos[1] + rd[1] * t;
                            if hx.abs() <= h && hy.abs() <= h {
                                let n = if rd[2] < 0.0 { [0.0, 0.0, 1.0] } else { [0.0, 0.0, -1.0] };
                                Some((n, hx / (2.0 * h) + 0.5, 0.5 - hy / (2.0 * h)))
                            } else { None }
                        } else { None }
                    } else { None }
                }
                Image3DShape::Cylinder => {
                    let r = 0.72f32;
                    let hh = 0.88f32;
                    let mut best_t = 1e9f32;
                    let mut best_hit: Option<([f32; 3], f32, f32)> = None;
                    // Side barrel
                    let a = rd[0] * rd[0] + rd[2] * rd[2];
                    if a > 1e-6 {
                        let b = 2.0 * (cam_pos[0] * rd[0] + cam_pos[2] * rd[2]);
                        let c = cam_pos[0] * cam_pos[0] + cam_pos[2] * cam_pos[2] - r * r;
                        let disc = b * b - 4.0 * a * c;
                        if disc >= 0.0 {
                            let t = (-b - disc.sqrt()) / (2.0 * a);
                            if t > 0.0 && t < best_t {
                                let hy = cam_pos[1] + rd[1] * t;
                                if hy.abs() <= hh {
                                    let hx = cam_pos[0] + rd[0] * t;
                                    let hz = cam_pos[2] + rd[2] * t;
                                    let u = 0.5 + hx.atan2(hz) / std::f32::consts::TAU;
                                    let v = 0.5 - hy / (2.0 * hh);
                                    best_t = t;
                                    best_hit = Some(([hx / r, 0.0, hz / r], u, v));
                                }
                            }
                        }
                    }
                    // Top & bottom caps
                    if rd[1].abs() > 1e-6 {
                        for &(cy_cap, ny) in &[(hh, 1.0f32), (-hh, -1.0f32)] {
                            let t = (cy_cap - cam_pos[1]) / rd[1];
                            if t > 0.0 && t < best_t {
                                let hx = cam_pos[0] + rd[0] * t;
                                let hz = cam_pos[2] + rd[2] * t;
                                if hx * hx + hz * hz <= r * r {
                                    best_t = t;
                                    best_hit = Some(([0.0, ny, 0.0], hx / (2.0 * r) + 0.5, hz / (2.0 * r) + 0.5));
                                }
                            }
                        }
                    }
                    best_hit
                }
            };

            let o = (py * out_w + px) * 4;
            if let Some((n, u, v)) = hit {
                let tc = sample_tex(u, v);
                let ndl1 = (n[0] * l1[0] + n[1] * l1[1] + n[2] * l1[2]).max(0.0);
                let ndl2 = (n[0] * l2[0] + n[1] * l2[1] + n[2] * l2[2]).max(0.0);
                let shade = (0.28 + 0.78 * ndl1 + 0.25 * ndl2).clamp(0.22, 1.25);
                let a = tc[3] / 255.0;
                out[o] = ((tc[0] * shade * a + bg.r() as f32 * (1.0 - a)).clamp(0.0, 255.0)) as u8;
                out[o + 1] = ((tc[1] * shade * a + bg.g() as f32 * (1.0 - a)).clamp(0.0, 255.0)) as u8;
                out[o + 2] = ((tc[2] * shade * a + bg.b() as f32 * (1.0 - a)).clamp(0.0, 255.0)) as u8;
                out[o + 3] = 255;
            } else {
                out[o] = bg.r();
                out[o + 1] = bg.g();
                out[o + 2] = bg.b();
                out[o + 3] = 255;
            }
        }
    }
    out
}

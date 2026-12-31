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

// =========================================================================
// Inkscape + FigCraft Hybrid SVG Tile Cache Engine
//   - 256×256 px LRU tile cache (256 KB/tile, capped at 160 tiles ≈ 40 MB)
//   - Half-stop LOD quantization (reuses tiles across small zooms & back/forth pans)
//   - Multi-core worker pool with center-out priority queue & generation cancellation
//   - FigCraft-style subtree bounding-box culling (via resvg::render_node)
//   - Mipmap pyramid fallback so transparent SVGs never flicker or double-blend
// =========================================================================
const SVG_TILE_SIZE: u32 = 256;
const SVG_MAX_CACHED_TILES: usize = 160;
const SVG_MAX_UPLOADS_PER_FRAME: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SvgTileKey {
    lod_q: i32,
    rotation: u8,
    tx: i32,
    ty: i32,
}

#[derive(Clone)]
struct CachedSvgTile {
    tex: TextureHandle,
    last_used: u64,
    uv_max: Pos2,
}

#[derive(Clone)]
struct SvgTileJob {
    key: SvgTileKey,
    tree: std::sync::Arc<resvg::usvg::Tree>,
    vb_w: f32,
    vb_h: f32,
    lod_scale: f32,
    wx0: f32,
    wy0: f32,
    wx1: f32,
    wy1: f32,
    px_w: u32,
    px_h: u32,
    use_culling: bool,
    generation: u64,
    dist_sq: f32,
}

struct SvgTileResult {
    key: SvgTileKey,
    rgba_premul: Vec<u8>,
    px_w: u32,
    px_h: u32,
    uv_max: Pos2,
}

struct SvgTileQueue {
    jobs: Vec<SvgTileJob>,
    in_flight: std::collections::HashSet<SvgTileKey>,
    active_gen: u64,
    done: Vec<SvgTileResult>,
}

impl Default for SvgTileQueue {
    fn default() -> Self {
        Self {
            jobs: Vec::new(),
            in_flight: std::collections::HashSet::new(),
            active_gen: 0,
            done: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct SvgTileState {
    tiles: std::collections::HashMap<SvgTileKey, CachedSvgTile>,
    tick: u64,
    generation: u64,
    active_lod_q: Option<i32>,
    lod_settle_deadline: Option<std::time::Instant>,
    use_culling: bool,
    queue: std::sync::Arc<(std::sync::Mutex<SvgTileQueue>, std::sync::Condvar)>,
    workers_running: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl SvgTileState {
    fn new(tree: &resvg::usvg::Group) -> Self {
        Self {
            tiles: std::collections::HashMap::new(),
            tick: 0,
            generation: 0,
            active_lod_q: None,
            lod_settle_deadline: None,
            use_culling: !tree_has_unbounded_leaf(tree),
            queue: std::sync::Arc::new((
                std::sync::Mutex::new(SvgTileQueue::default()),
                std::sync::Condvar::new(),
            )),
            workers_running: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    fn evict_lru(&mut self) {
        while self.tiles.len() > SVG_MAX_CACHED_TILES {
            let oldest = self
                .tiles
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| *k);
            if let Some(k) = oldest {
                self.tiles.remove(&k);
            } else {
                break;
            }
        }
    }
}

fn tree_has_unbounded_leaf(group: &resvg::usvg::Group) -> bool {
    for child in group.children() {
        match child {
            resvg::usvg::Node::Group(g) => {
                if !g.should_isolate() {
                    if tree_has_unbounded_leaf(g) {
                        return true;
                    }
                } else if g.abs_layer_bounding_box().width() <= 0.0
                    || g.abs_layer_bounding_box().height() <= 0.0
                {
                    return true;
                }
            }
            other => {
                if other.abs_layer_bounding_box().is_none() {
                    return true;
                }
            }
        }
    }
    false
}

fn svg_rot_transform(rotation: u8, vb_w: f32, vb_h: f32) -> (tiny_skia::Transform, f32, f32) {
    let mut tf = tiny_skia::Transform::identity();
    match rotation % 4 {
        1 => {
            tf = tf.post_rotate(90.0).post_translate(vb_h, 0.0);
            (tf, vb_h, vb_w)
        }
        2 => {
            tf = tf.post_rotate(180.0).post_translate(vb_w, vb_h);
            (tf, vb_w, vb_h)
        }
        3 => {
            tf = tf.post_rotate(270.0).post_translate(0.0, vb_w);
            (tf, vb_h, vb_w)
        }
        _ => (tf, vb_w, vb_h),
    }
}

fn rect_intersects_f32(a: [f32; 4], b: [f32; 4]) -> bool {
    a[2] >= b[0] && a[0] <= b[2] && a[3] >= b[1] && a[1] <= b[3]
}

fn node_cull_rect(node: &resvg::usvg::Node) -> Option<[f32; 4]> {
    let r = match node {
        resvg::usvg::Node::Group(g) => {
            let lb = g.abs_layer_bounding_box();
            let sb = g.abs_stroke_bounding_box();
            return Some([
                lb.left().min(sb.left()),
                lb.top().min(sb.top()),
                lb.right().max(sb.right()),
                lb.bottom().max(sb.bottom()),
            ]);
        }
        resvg::usvg::Node::Path(p) => p.abs_stroke_bounding_box(),
        resvg::usvg::Node::Image(im) => im.abs_bounding_box(),
        resvg::usvg::Node::Text(t) => t.abs_stroke_bounding_box(),
    };
    Some([r.left(), r.top(), r.right(), r.bottom()])
}

fn render_culled_nodes(
    group: &resvg::usvg::Group,
    parent_abs_tf: tiny_skia::Transform,
    tile_tf: tiny_skia::Transform,
    tile_orig_rect: [f32; 4],
    pm: &mut tiny_skia::PixmapMut,
) {
    for child in group.children() {
        if let Some(cr) = node_cull_rect(child) {
            if !rect_intersects_f32(cr, tile_orig_rect) {
                continue;
            }
        }
        match child {
            resvg::usvg::Node::Group(g) if !g.should_isolate() => {
                render_culled_nodes(g, g.abs_transform(), tile_tf, tile_orig_rect, pm);
            }
            _ => {
                if let Some(lb) = child.abs_layer_bounding_box() {
                    // render_node applies pre_translate(-lb.x(), -lb.y()); pre_translate(+lb) cancels it cleanly.
                    let node_tf = tile_tf
                        .pre_concat(parent_abs_tf)
                        .pre_translate(lb.x(), lb.y());
                    resvg::render_node(child, node_tf, pm);
                }
            }
        }
    }
}

fn render_svg_tile(job: &SvgTileJob) -> Option<Vec<u8>> {
    let w = job.px_w as usize;
    let h = job.px_h as usize;
    let total = w.saturating_mul(h).saturating_mul(4);
    if total == 0 || w == 0 || h == 0 {
        return None;
    }

    let (rot_tf, _, _) = svg_rot_transform(job.key.rotation, job.vb_w, job.vb_h);
    let tile_tf = rot_tf
        .post_translate(-job.wx0, -job.wy0)
        .post_scale(job.lod_scale, job.lod_scale);

    let mut rgba_premul = vec![0u8; total];
    let mut pm = tiny_skia::PixmapMut::from_bytes(&mut rgba_premul, job.px_w, job.px_h)?;

    if job.use_culling {
        if let Some(inv) = rot_tf.invert() {
            let corners = [
                (job.wx0, job.wy0),
                (job.wx1, job.wy0),
                (job.wx0, job.wy1),
                (job.wx1, job.wy1),
            ];
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for (cx, cy) in corners {
                let mut pt = tiny_skia::Point::from_xy(cx, cy);
                inv.map_point(&mut pt);
                min_x = min_x.min(pt.x);
                min_y = min_y.min(pt.y);
                max_x = max_x.max(pt.x);
                max_y = max_y.max(pt.y);
            }
            let pad = (4.0 / job.lod_scale.max(0.01)).max(1.0);
            let tile_orig = [min_x - pad, min_y - pad, max_x + pad, max_y + pad];
            render_culled_nodes(
                job.tree.root(),
                tiny_skia::Transform::identity(),
                tile_tf,
                tile_orig,
                &mut pm,
            );
            return Some(rgba_premul);
        }
    }

    resvg::render(&job.tree, tile_tf, &mut pm);
    Some(rgba_premul)
}

fn ensure_svg_tile_workers(state: &SvgTileState, ctx: &egui::Context) {
    use std::sync::atomic::Ordering;
    let target_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(2, 6);

    loop {
        let cur = state.workers_running.load(Ordering::SeqCst);
        if cur >= target_threads {
            break;
        }
        if state
            .workers_running
            .compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            continue;
        }

        let queue_arc = std::sync::Arc::clone(&state.queue);
        let running = std::sync::Arc::clone(&state.workers_running);
        let ctx_clone = ctx.clone();

        std::thread::spawn(move || {
            let (lock, cvar) = &*queue_arc;
            loop {
                let job = {
                    let mut q = match lock.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    loop {
                        // Drop queued work superseded by a newer zoom/rotation generation
                        if !q.jobs.is_empty() && q.jobs[0].generation != q.active_gen {
                            let ag = q.active_gen;
                            q.jobs.retain(|j| j.generation == ag);
                        }
                        if let Some(j) = q.jobs.pop() {
                            break Some(j);
                        }
                        let (next_q, wait_res) =
                            match cvar.wait_timeout(q, std::time::Duration::from_millis(1500)) {
                                Ok(r) => r,
                                Err(_) => return,
                            };
                        q = next_q;
                        if q.jobs.is_empty() && wait_res.timed_out() {
                            break None;
                        }
                    }
                };
                let Some(job) = job else {
                    break;
                };

                let rendered = render_svg_tile(&job);
                if let Ok(mut q) = lock.lock() {
                    q.in_flight.remove(&job.key);
                    if let Some(rgba_premul) = rendered {
                        q.done.push(SvgTileResult {
                            key: job.key,
                            rgba_premul,
                            px_w: job.px_w,
                            px_h: job.px_h,
                            uv_max: Pos2::new(
                                (((job.wx1 - job.wx0) * job.lod_scale) / job.px_w as f32)
                                    .clamp(0.01, 1.0),
                                (((job.wy1 - job.wy0) * job.lod_scale) / job.px_h as f32)
                                    .clamp(0.01, 1.0),
                            ),
                        });
                    }
                }
                ctx_clone.request_repaint();
            }
            running.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

fn paint_clipped_tex(painter: &egui::Painter, clip: Rect, tex_id: egui::TextureId, img_rect: Rect, uv: Rect) {
    let c = clip.intersect(img_rect);
    if c.width() > 0.25 && c.height() > 0.25 {
        painter.with_clip_rect(c).image(tex_id, img_rect, uv, Color32::WHITE);
    }
}

fn paint_tile_fallback(
    painter: &egui::Painter,
    tile_rect: Rect,
    wx0: f32,
    wy0: f32,
    wx1: f32,
    wy1: f32,
    rotation: u8,
    target_lod_q: i32,
    rot_vb_w: f32,
    rot_vb_h: f32,
    img_rect: Rect,
    base_tex_id: egui::TextureId,
    state: &mut SvgTileState,
) {
    // Prefer closest cached mipmap tile covering this region (Inkscape / Google-Maps style)
    let mut best: Option<(i32, SvgTileKey, Rect, Pos2, egui::TextureId)> = None;
    for (&k, entry) in &state.tiles {
        if k.rotation != rotation || k.lod_q == target_lod_q {
            continue;
        }
        let span = SVG_TILE_SIZE as f32 / 2.0f32.powf(k.lod_q as f32 * 0.5);
        let kx0 = k.tx as f32 * span;
        let ky0 = k.ty as f32 * span;
        let kx1 = ((k.tx + 1) as f32 * span).min(rot_vb_w);
        let ky1 = ((k.ty + 1) as f32 * span).min(rot_vb_h);
        if kx0 <= wx0 + 0.01 && ky0 <= wy0 + 0.01 && kx1 >= wx1 - 0.01 && ky1 >= wy1 - 0.01 {
            let dist = (k.lod_q - target_lod_q).abs();
            // Slightly prefer coarser (sharper coverage) over extreme over-zoom when tied
            if best.as_ref().map(|b| dist < b.0).unwrap_or(true) {
                let kr = Rect::from_min_max(
                    Pos2::new(
                        img_rect.left() + (kx0 / rot_vb_w) * img_rect.width(),
                        img_rect.top() + (ky0 / rot_vb_h) * img_rect.height(),
                    ),
                    Pos2::new(
                        img_rect.left() + (kx1 / rot_vb_w) * img_rect.width(),
                        img_rect.top() + (ky1 / rot_vb_h) * img_rect.height(),
                    ),
                );
                best = Some((dist, k, kr, entry.uv_max, entry.tex.id()));
            }
        }
    }
    if let Some((_, best_key, kr, uv_max, tex_id)) = best {
        if let Some(e) = state.tiles.get_mut(&best_key) {
            e.last_used = state.tick;
        }
        painter.with_clip_rect(tile_rect).image(
            tex_id,
            kr,
            Rect::from_min_max(Pos2::ZERO, uv_max),
            Color32::WHITE,
        );
    } else {
        paint_clipped_tex(
            painter,
            tile_rect,
            base_tex_id,
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        );
    }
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

    // Hybrid Inkscape + FigCraft SVG Rendering Pipeline:
    //   256×256 multi-core LRU tile cache + half-stop LOD pyramid + subtree bbox culling.
    let mut drew_live_svg = false;
    if let (Some(ref tree), Some((vb_w, vb_h))) = (&img.svg_tree, img.svg_viewbox) {
        let vis_rect = img_rect.intersect(canvas_rect);
        if vis_rect.width() > 2.0 && vis_rect.height() > 2.0 {
            let cache_key = egui::Id::new((
                "ufo_svg_tile_vp",
                std::sync::Arc::as_ptr(tree) as usize,
                ui.id(),
            ));
            let mut state: SvgTileState = ui
                .ctx()
                .data(|d| d.get_temp(cache_key))
                .unwrap_or_else(|| SvgTileState::new(tree.root()));
            state.tick = state.tick.wrapping_add(1);

            // 1. Upload finished tiles (capped per frame so UI stays locked at 120 FPS)
            let mut more_pending_upload = false;
            let drained: Vec<SvgTileResult> = state
                .queue
                .0
                .lock()
                .ok()
                .map(|mut q| {
                    let take_n = q.done.len().min(SVG_MAX_UPLOADS_PER_FRAME);
                    let batch: Vec<_> = q.done.drain(..take_n).collect();
                    more_pending_upload = !q.done.is_empty();
                    batch
                })
                .unwrap_or_default();
            for res in drained {
                let ci = ColorImage::from_rgba_premultiplied(
                    [res.px_w as usize, res.px_h as usize],
                    &res.rgba_premul,
                );
                let tex = ui.ctx().load_texture(
                    format!(
                        "ufo_svg_t_{:?}_{}_{}_{}_{}",
                        ui.id(),
                        res.key.lod_q,
                        res.key.rotation,
                        res.key.tx,
                        res.key.ty
                    ),
                    ci,
                    TextureOptions::LINEAR,
                );
                state.tiles.insert(
                    res.key,
                    CachedSvgTile {
                        tex,
                        last_used: state.tick,
                        uv_max: res.uv_max,
                    },
                );
            }
            if more_pending_upload {
                ui.ctx().request_repaint();
            }
            state.evict_lru();

            // 2. Compute half-stop quantized LOD scale for the rotated viewBox
            let (_, rot_vb_w, rot_vb_h) = svg_rot_transform(opts.rotation_steps, vb_w, vb_h);
            let rot_vb_w = rot_vb_w.max(1.0);
            let rot_vb_h = rot_vb_h.max(1.0);
            let ppp = ui.ctx().pixels_per_point().clamp(1.0, 2.25);
            let raw_px_per_vb = ((img_rect.width() / rot_vb_w) * ppp).max(0.01);
            let target_lod_q = (raw_px_per_vb.log2() * 2.0).round().clamp(-8.0, 16.0) as i32;

            let spring_nearly_done = (opts.zoom_spring.target - opts.zoom_spring.value).abs()
                <= opts.zoom_spring.target.abs().max(0.001) * 0.04;
            let now = std::time::Instant::now();
            let active_lod_q = match state.active_lod_q {
                None => {
                    state.active_lod_q = Some(target_lod_q);
                    state.lod_settle_deadline = None;
                    target_lod_q
                }
                Some(prev) if prev == target_lod_q => {
                    state.lod_settle_deadline = None;
                    prev
                }
                Some(prev) => {
                    if !moving_z || spring_nearly_done {
                        match state.lod_settle_deadline {
                            Some(dl) if now < dl => {
                                ui.ctx().request_repaint_after(dl.saturating_duration_since(now));
                                prev
                            }
                            _ => {
                                state.active_lod_q = Some(target_lod_q);
                                state.lod_settle_deadline = None;
                                state.generation = state.generation.wrapping_add(1);
                                target_lod_q
                            }
                        }
                    } else {
                        // Brief settle debounce while actively wheel-zooming so we don't churn intermediate LODs
                        state.lod_settle_deadline = Some(now + std::time::Duration::from_millis(28));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(32));
                        prev
                    }
                }
            };
            let lod_scale = 2.0f32.powf(active_lod_q as f32 * 0.5);
            let tile_span = SVG_TILE_SIZE as f32 / lod_scale;

            // 3. Enumerate visible tiles in rotated viewBox space
            let u0 = ((vis_rect.left() - img_rect.left()) / img_rect.width().max(1.0)).clamp(0.0, 1.0);
            let v0 = ((vis_rect.top() - img_rect.top()) / img_rect.height().max(1.0)).clamp(0.0, 1.0);
            let u1 = ((vis_rect.right() - img_rect.left()) / img_rect.width().max(1.0)).clamp(0.0, 1.0);
            let v1 = ((vis_rect.bottom() - img_rect.top()) / img_rect.height().max(1.0)).clamp(0.0, 1.0);

            let vis_wx0 = u0 * rot_vb_w;
            let vis_wy0 = v0 * rot_vb_h;
            let vis_wx1 = u1 * rot_vb_w;
            let vis_wy1 = v1 * rot_vb_h;

            let max_tx = ((rot_vb_w / tile_span).ceil() as i32 - 1).max(0);
            let max_ty = ((rot_vb_h / tile_span).ceil() as i32 - 1).max(0);
            let tx0 = (vis_wx0 / tile_span).floor().max(0.0) as i32;
            let ty0 = (vis_wy0 / tile_span).floor().max(0.0) as i32;
            let tx1 = ((vis_wx1 / tile_span).ceil() as i32 - 1).clamp(0, max_tx);
            let ty1 = ((vis_wy1 / tile_span).ceil() as i32 - 1).clamp(0, max_ty);

            let center_wx = (vis_wx0 + vis_wx1) * 0.5;
            let center_wy = (vis_wy0 + vis_wy1) * 0.5;
            let mut new_jobs: Vec<SvgTileJob> = Vec::new();

            // 4. Paint every visible tile (exact cached tile OR closest mipmap fallback / base strip)
            let base_tex_id = tex.id();
            for ty in ty0..=ty1 {
                let wy0 = ty as f32 * tile_span;
                let wy1 = ((ty + 1) as f32 * tile_span).min(rot_vb_h);
                if wy1 <= wy0 + 0.001 {
                    continue;
                }
                for tx in tx0..=tx1 {
                    let wx0 = tx as f32 * tile_span;
                    let wx1 = ((tx + 1) as f32 * tile_span).min(rot_vb_w);
                    if wx1 <= wx0 + 0.001 {
                        continue;
                    }
                    let tile_rect = Rect::from_min_max(
                        Pos2::new(
                            img_rect.left() + (wx0 / rot_vb_w) * img_rect.width(),
                            img_rect.top() + (wy0 / rot_vb_h) * img_rect.height(),
                        ),
                        Pos2::new(
                            img_rect.left() + (wx1 / rot_vb_w) * img_rect.width(),
                            img_rect.top() + (wy1 / rot_vb_h) * img_rect.height(),
                        ),
                    );
                    let key = SvgTileKey {
                        lod_q: active_lod_q,
                        rotation: opts.rotation_steps,
                        tx,
                        ty,
                    };
                    if let Some(entry) = state.tiles.get_mut(&key) {
                        entry.last_used = state.tick;
                        painter.image(
                            entry.tex.id(),
                            tile_rect,
                            Rect::from_min_max(Pos2::ZERO, entry.uv_max),
                            Color32::WHITE,
                        );
                    } else {
                        paint_tile_fallback(
                            painter,
                            tile_rect,
                            wx0,
                            wy0,
                            wx1,
                            wy1,
                            opts.rotation_steps,
                            active_lod_q,
                            rot_vb_w,
                            rot_vb_h,
                            img_rect,
                            base_tex_id,
                            &mut state,
                        );
                        if new_jobs.len() < 96 {
                            let px_w = ((wx1 - wx0) * lod_scale).ceil().clamp(1.0, SVG_TILE_SIZE as f32) as u32;
                            let px_h = ((wy1 - wy0) * lod_scale).ceil().clamp(1.0, SVG_TILE_SIZE as f32) as u32;
                            let dx = (wx0 + wx1) * 0.5 - center_wx;
                            let dy = (wy0 + wy1) * 0.5 - center_wy;
                            new_jobs.push(SvgTileJob {
                                key,
                                tree: std::sync::Arc::clone(tree),
                                vb_w,
                                vb_h,
                                lod_scale,
                                wx0,
                                wy0,
                                wx1,
                                wy1,
                                px_w,
                                px_h,
                                use_culling: state.use_culling,
                                generation: state.generation,
                                dist_sq: dx * dx + dy * dy,
                            });
                        }
                    }
                }
            }

            // 5. Enqueue missing tiles sorted center-out (pop() takes closest to center first!)
            if !new_jobs.is_empty() {
                let mut should_wake = false;
                if let Ok(mut q) = state.queue.0.lock() {
                    q.active_gen = state.generation;
                    for job in new_jobs {
                        if !q.in_flight.contains(&job.key) {
                            q.in_flight.insert(job.key);
                            q.jobs.push(job);
                            should_wake = true;
                        }
                    }
                    if should_wake {
                        // Sort descending by distance so pop() delivers center tiles first
                        q.jobs.sort_by(|a, b| {
                            b.dist_sq
                                .partial_cmp(&a.dist_sq)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        });
                    }
                }
                if should_wake {
                    state.queue.1.notify_all();
                    ensure_svg_tile_workers(&state, ui.ctx());
                }
            }

            drew_live_svg = true;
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

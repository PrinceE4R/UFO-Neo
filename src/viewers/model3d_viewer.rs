use crate::spring::{track_tooltip, SpringF32};
use crate::theme::Palette;
use crate::viewers::model3d_decode::{
    mat4_mul, mat4_mul_point, normalize_quat, trs_to_mat4, AlphaMode3D, AnimInterpolation3D,
    AnimProperty, LoadedModel3D, Material3D, PrimitiveMode3D, SubMesh, Texture3D, MAT4_ID,
};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadingMode {
    Textured,
    Solid,
    Wireframe,
    XRay,
    Points,
    SkeletonOnly,
}

impl ShadingMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Textured => "TEXTURED",
            Self::Solid => "SOLID",
            Self::Wireframe => "WIREFRAME",
            Self::XRay => "X-RAY",
            Self::Points => "POINTS",
            Self::SkeletonOnly => "SKELETON",
        }
    }

    pub const ALL: [ShadingMode; 6] = [
        ShadingMode::Textured,
        ShadingMode::Solid,
        ShadingMode::Wireframe,
        ShadingMode::XRay,
        ShadingMode::Points,
        ShadingMode::SkeletonOnly,
    ];
}

pub struct Model3DViewOptions {
    pub shading: ShadingMode,
    pub orthographic: bool,
    pub show_grid: bool,
    pub anti_aliasing: bool,
    pub auto_smooth: bool,
    pub auto_smooth_angle: f32,
    // Blender-style Quaternion Camera Rig (zero gimbal lock, infinite 360° orbit over poles!)
    pub orientation: [f32; 4],
    pub target_orientation: [f32; 4],
    pub orbit_yaw_sign: f32,
    pub orbit_active: bool,
    pub warp_skip_frames: u8,
    pub dist_spring: SpringF32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub active_anim: Option<usize>,
    pub anim_playing: bool,
    pub anim_time: f32,
    pub anim_speed: f32,
    pub anim_loop: bool,
    pub override_tex: Option<usize>,
    pub splat_size_scale: f32,
    pub dirty: bool,
    pub refine_timer: f32,
    pub last_buf_size: (u32, u32),
    pub last_canvas_aspect: f32,
    pub last_palette_key: (Color32, Color32, Color32),
    pub gpu_renderer: Option<crate::viewers::model3d_wgpu::Model3DWgpuRenderer>,
}

#[inline]
fn quat_from_axis_angle(axis: [f32; 3], angle: f32) -> [f32; 4] {
    let half = angle * 0.5;
    let (s, c) = half.sin_cos();
    let a = normalize3(axis);
    [a[0] * s, a[1] * s, a[2] * s, c]
}

#[inline]
fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    normalize_quat([
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ])
}

#[inline]
fn quat_rotate_vec3(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let qv = [q[0], q[1], q[2]];
    let t = scale3(cross3(qv, v), 2.0);
    add3(add3(v, scale3(t, q[3])), cross3(qv, t))
}

#[inline]
fn quat_from_yaw_pitch(yaw: f32, pitch: f32) -> [f32; 4] {
    let qy = quat_from_axis_angle([0.0, 1.0, 0.0], yaw);
    let qx = quat_from_axis_angle([1.0, 0.0, 0.0], -pitch);
    quat_mul(qy, qx)
}

impl Default for Model3DViewOptions {
    fn default() -> Self {
        let init_q = quat_from_yaw_pitch(0.55, 0.32);
        Self {
            shading: ShadingMode::Textured,
            orthographic: false,
            show_grid: true,
            anti_aliasing: true,
            auto_smooth: false,
            auto_smooth_angle: 45.0,
            orientation: init_q,
            target_orientation: init_q,
            orbit_yaw_sign: 1.0,
            orbit_active: false,
            warp_skip_frames: 0,
            dist_spring: SpringF32::snappy(2.75),
            pan_x: 0.0,
            pan_y: 0.0,
            active_anim: None,
            anim_playing: true,
            anim_time: 0.0,
            anim_speed: 1.0,
            anim_loop: true,
            override_tex: None,
            splat_size_scale: 1.0,
            dirty: true,
            refine_timer: 0.0,
            last_buf_size: (0, 0),
            last_canvas_aspect: 0.0,
            last_palette_key: (Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::TRANSPARENT),
            gpu_renderer: None,
        }
    }
}

impl Model3DViewOptions {
    pub fn for_model(model: &LoadedModel3D) -> Self {
        let mut opts = Self::default();
        if model.meshes.is_empty() && !model.nodes.is_empty() && model.splats.is_empty() {
            opts.shading = ShadingMode::SkeletonOnly;
        }
        if !model.meshes.is_empty() && model.meshes.iter().any(|m| !m.has_authored_normals) {
            opts.auto_smooth = true;
        }
        if !model.animations.is_empty() {
            opts.active_anim = Some(0);
            opts.anim_playing = true;
        }
        opts
    }

    /// Latch camera-up hemisphere when an orbit drag stroke starts (matches Blender turntable feel!).
    pub fn begin_orbit_stroke(&mut self) {
        let local_up = quat_rotate_vec3(self.orientation, [0.0, 1.0, 0.0]);
        self.orbit_yaw_sign = if local_up[1] >= 0.0 { 1.0 } else { -1.0 };
        self.orbit_active = true;
    }

    /// Apply free 360° quaternion orbit (zero pitch clamping, continuous over poles).
    pub fn apply_orbit_delta(&mut self, dx: f32, dy: f32) {
        let yaw_q = quat_from_axis_angle([0.0, 1.0, 0.0], -dx * 0.0085 * self.orbit_yaw_sign);
        let pitch_q = quat_from_axis_angle([1.0, 0.0, 0.0], -dy * 0.0085);
        // World-Y yaw * current * Local-X pitch
        let next = quat_mul(quat_mul(yaw_q, self.orientation), pitch_q);
        self.orientation = next;
        self.target_orientation = next;
        self.dirty = true;
    }

    pub fn reset_view(&mut self) {
        self.target_orientation = quat_from_yaw_pitch(0.55, 0.32);
        self.dist_spring.target = 2.75;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.dirty = true;
    }

    pub fn snap_to_ortho(&mut self, yaw: f32, pitch: f32) {
        self.target_orientation = quat_from_yaw_pitch(yaw, pitch);
        self.orthographic = true;
        self.dirty = true;
    }

    pub fn rotate_roll_90(&mut self, clockwise: bool) {
        let delta = if clockwise {
            -std::f32::consts::FRAC_PI_2
        } else {
            std::f32::consts::FRAC_PI_2
        };
        let roll_q = quat_from_axis_angle([0.0, 0.0, 1.0], delta);
        self.target_orientation = quat_mul(self.target_orientation, roll_q);
        self.dirty = true;
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CameraBasis {
    pub(crate) right: [f32; 3],
    pub(crate) up: [f32; 3],
    pub(crate) forward: [f32; 3],
    pub(crate) eye: [f32; 3],
    pub(crate) dist: f32,
    pub(crate) ortho: bool,
    fov_scale: f32,
    w: f32,
    h: f32,
}

impl CameraBasis {
    fn from_opts(opts: &Model3DViewOptions, w: f32, h: f32) -> Self {
        let dist = opts.dist_spring.value.clamp(0.002, 5000.0);
        let q = normalize_quat(opts.orientation);
        let right = normalize3(quat_rotate_vec3(q, [1.0, 0.0, 0.0]));
        let up = normalize3(quat_rotate_vec3(q, [0.0, 1.0, 0.0]));
        let dir = normalize3(quat_rotate_vec3(q, [0.0, 0.0, 1.0]));
        let forward = scale3(dir, -1.0);

        let target = add3(scale3(right, opts.pan_x), scale3(up, opts.pan_y));
        let eye = add3(target, scale3(dir, dist));

        Self {
            right,
            up,
            forward,
            eye,
            dist,
            ortho: opts.orthographic,
            fov_scale: h.min(w) * 0.95,
            w,
            h,
        }
    }

    #[inline]
    fn world_to_cam(&self, p: [f32; 3]) -> [f32; 3] {
        let d = sub3(p, self.eye);
        [dot3(d, self.right), dot3(d, self.up), dot3(d, self.forward)]
    }

    #[inline]
    fn project(&self, p: [f32; 3]) -> Option<(f32, f32, f32)> {
        let c = self.world_to_cam(p);
        if self.ortho {
            let s = self.fov_scale / (self.dist * 0.85).max(0.1);
            let sx = self.w * 0.5 + c[0] * s;
            let sy = self.h * 0.5 - c[1] * s;
            Some((sx, sy, c[2]))
        } else {
            if c[2] <= 0.04 {
                return None;
            }
            let inv_z = 1.0 / c[2];
            let sx = self.w * 0.5 + c[0] * self.fov_scale * inv_z;
            let sy = self.h * 0.5 - c[1] * self.fov_scale * inv_z;
            Some((sx, sy, c[2]))
        }
    }
}

/// Render the interactive 3D Model / Animation / Gaussian Splat viewport
/// using Native Hardware WGPU (4× MSAA + Cook-Torrance PBR) when available!
pub fn render_model3d_viewer(
    ui: &mut Ui,
    model: &mut LoadedModel3D,
    opts: &mut Model3DViewOptions,
    tex_out: &mut Option<TextureHandle>,
    wgpu_state: Option<&eframe::egui_wgpu::RenderState>,
    fullscreen: bool,
    p: &Palette,
) {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.033);
    let avail = ui.available_size().max(Vec2::new(160.0, 160.0));
    let (canvas_rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());

    // 0. Instant Theme / Major-Minor / Dark-Light color reactivity
    let pal_key = (p.bg_canvas, p.accent, p.bg_surface);
    if opts.last_palette_key != pal_key {
        opts.last_palette_key = pal_key;
        opts.dirty = true;
    }

    // 1. Advance embedded animation playback (one clip at a time)
    let mut anim_advanced = false;
    if let Some(aidx) = opts.active_anim {
        if let Some(clip) = model.animations.get(aidx) {
            if opts.anim_playing && clip.duration > 0.0 {
                opts.anim_time += dt * opts.anim_speed;
                if opts.anim_loop {
                    opts.anim_time = opts.anim_time.rem_euclid(clip.duration);
                } else if opts.anim_time >= clip.duration {
                    opts.anim_time = clip.duration;
                    opts.anim_playing = false;
                }
                anim_advanced = true;
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        }
    }

    // 2. Orbit / Pan / Zoom interactions (Mouse + Middle-Click / Alt+Left-Click + Touchpad)
    let cube_panel_rect = Rect::from_min_size(
        Pos2::new(
            canvas_rect.right() - 124.0,
            canvas_rect.top() + if fullscreen { 56.0 } else { 12.0 },
        ),
        Vec2::new(112.0, 164.0),
    );
    let pointer_in_cube = resp
        .hover_pos()
        .map_or(false, |pos| cube_panel_rect.contains(pos));

    let mut is_interacting = false;
    if !pointer_in_cube {
        if resp.dragged_by(egui::PointerButton::Primary) {
            let delta = resp.drag_delta();
            let pan_mod = ui.ctx().input(|i| i.modifiers.shift || i.modifiers.alt);
            if pan_mod {
                let scale = opts.dist_spring.value * 0.0022;
                opts.pan_x -= delta.x * scale;
                opts.pan_y += delta.y * scale;
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else {
                if !opts.orbit_active {
                    opts.begin_orbit_stroke();
                }
                // Blender-style infinite cursor wrap across viewport edges (ignore single-frame warp delta)
                if opts.warp_skip_frames > 0 {
                    opts.warp_skip_frames -= 1;
                } else if delta.length_sq() > 0.0 && delta.length() < 260.0 {
                    opts.apply_orbit_delta(delta.x, delta.y);
                }

                if let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                    let margin = 8.0;
                    let min_x = canvas_rect.left() + margin;
                    let max_x = canvas_rect.right() - margin;
                    let min_y = canvas_rect.top() + margin;
                    let max_y = canvas_rect.bottom() - margin;
                    if max_x > min_x + 40.0 && max_y > min_y + 40.0 {
                        let mut wrapped = pos;
                        let mut did_wrap = false;
                        if pos.x <= min_x {
                            wrapped.x = max_x - 6.0;
                            did_wrap = true;
                        } else if pos.x >= max_x {
                            wrapped.x = min_x + 6.0;
                            did_wrap = true;
                        }
                        if pos.y <= min_y {
                            wrapped.y = max_y - 6.0;
                            did_wrap = true;
                        } else if pos.y >= max_y {
                            wrapped.y = min_y + 6.0;
                            did_wrap = true;
                        }
                        if did_wrap {
                            opts.warp_skip_frames = 2;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CursorPosition(wrapped));
                        }
                    }
                }
            }
            is_interacting = true;
            opts.dirty = true;
            ui.ctx().request_repaint();
        } else {
            opts.orbit_active = false;
            opts.warp_skip_frames = 0;
        }
        if resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
        {
            let delta = resp.drag_delta();
            let scale = opts.dist_spring.value * 0.0022;
            opts.pan_x -= delta.x * scale;
            opts.pan_y += delta.y * scale;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            is_interacting = true;
            opts.dirty = true;
            ui.ctx().request_repaint();
        }
        if resp.hovered() {
            let (zoom_d, smooth_scroll, shift_or_alt) = ui.ctx().input(|i| {
                (
                    i.zoom_delta(),
                    i.smooth_scroll_delta,
                    i.modifiers.shift || i.modifiers.alt,
                )
            });

            // Native Touchpad pinch-to-zoom
            if (zoom_d - 1.0).abs() > 0.001 {
                opts.dist_spring.target =
                    (opts.dist_spring.target / zoom_d).clamp(0.002, 5000.0);
                is_interacting = true;
                opts.dirty = true;
                ui.ctx().request_repaint();
            } else if smooth_scroll.x.abs() > 0.1 {
                // Touchpad two-finger gesture: pan with Shift/Alt, else smooth 360° quaternion orbit
                if shift_or_alt {
                    let scale = opts.dist_spring.value * 0.0026;
                    opts.pan_x -= smooth_scroll.x * scale;
                    opts.pan_y += smooth_scroll.y * scale;
                } else {
                    opts.begin_orbit_stroke();
                    opts.apply_orbit_delta(smooth_scroll.x, smooth_scroll.y);
                }
                is_interacting = true;
                opts.dirty = true;
                ui.ctx().request_repaint();
            } else if smooth_scroll.y.abs() > 0.1 {
                // Vertical scroll wheel zoom
                let factor = (1.0 - smooth_scroll.y * 0.0026).clamp(0.62, 1.55);
                opts.dist_spring.target =
                    (opts.dist_spring.target * factor).clamp(0.002, 5000.0);
                is_interacting = true;
                opts.dirty = true;
                ui.ctx().request_repaint();
            }
        }
        if resp.double_clicked() {
            opts.reset_view();
            ui.ctx().request_repaint();
        }
    }

    // 3. Step smooth quaternion slerp & damped distance spring (matches viewport.rs feel!)
    let q_dot = (opts.orientation[0] * opts.target_orientation[0]
        + opts.orientation[1] * opts.target_orientation[1]
        + opts.orientation[2] * opts.target_orientation[2]
        + opts.orientation[3] * opts.target_orientation[3])
        .abs();
    let mut q_moving = false;
    if q_dot < 0.99995 {
        let t = 1.0 - (-18.0 * dt).exp();
        opts.orientation = nlerp_quat(opts.orientation, opts.target_orientation, t);
        q_moving = true;
    } else {
        opts.orientation = opts.target_orientation;
    }
    let m4 = opts.dist_spring.step(dt);
    if q_moving || m4 {
        is_interacting = true;
        opts.dirty = true;
        ui.ctx().request_repaint();
    }

    // 4. Native Hardware WGPU 3D Renderer (4× MSAA, Depth32Float, Cook-Torrance PBR, 120+ FPS!)
    //    Falls back seamlessly to CPU rasterizer for Gaussian Splats, Skeleton-Only, or active skinned animations.
    let use_wgpu_hw = wgpu_state.is_some()
        && !model.meshes.is_empty()
        && !model.is_gaussian_splat()
        && opts.shading != ShadingMode::SkeletonOnly
        && opts.active_anim.is_none();

    let painter = ui.painter_at(canvas_rect);
    let mut painted_gpu = false;
    if use_wgpu_hw {
        if let Some(rs) = wgpu_state {
            let ppp = ui.ctx().pixels_per_point();
            let gw = (canvas_rect.width() * ppp).round().clamp(160.0, 2560.0) as u32;
            let gh = (canvas_rect.height() * ppp).round().clamp(160.0, 2560.0) as u32;
            let cam = CameraBasis::from_opts(opts, gw as f32, gh as f32);
            if opts.gpu_renderer.is_none() {
                opts.gpu_renderer = Some(
                    crate::viewers::model3d_wgpu::Model3DWgpuRenderer::new(rs, opts.anti_aliasing),
                );
            }
            if let Some(mut gpu) = opts.gpu_renderer.take() {
                let tid = gpu.render(rs, model, opts, &cam, gw, gh, p);
                opts.gpu_renderer = Some(gpu);
                if let Some(tex_id) = tid {
                    painter.image(
                        tex_id,
                        canvas_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    opts.dirty = false;
                    painted_gpu = true;
                }
            }
        }
    }

    if !painted_gpu {
        // Hybrid CPU fallback for Gaussian Splats, Skeleton-Only, and Skinned Animations
        let total_tris = model.total_triangles();
        let heavy_scene = model.splats.len() > 25_000 || total_tris > 25_000;
        let moving = is_interacting || anim_advanced;
        let res_scale = if moving && heavy_scene {
            0.54
        } else if moving {
            0.68
        } else {
            1.0
        };

        let raw_w = (canvas_rect.width() * res_scale).max(160.0);
        let raw_h = (canvas_rect.height() * res_scale).max(160.0);
        let max_dim = if moving { 900.0 } else { 1280.0 };
        let cap = (max_dim / raw_w.max(raw_h)).min(1.0);
        let target_w = (raw_w * cap).round().clamp(160.0, 1280.0) as u32;
        let target_h = (raw_h * cap).round().clamp(160.0, 1280.0) as u32;
        let canvas_aspect = canvas_rect.width() / canvas_rect.height().max(1.0);

        if opts.last_buf_size != (target_w, target_h)
            || (opts.last_canvas_aspect - canvas_aspect).abs() > 0.002
        {
            opts.dirty = true;
        }
        if is_interacting {
            opts.refine_timer = 0.075;
        } else if opts.refine_timer > 0.0 {
            opts.refine_timer -= dt;
            if opts.refine_timer <= 0.0 {
                opts.dirty = true;
            } else {
                ui.ctx().request_repaint();
            }
        }

        if opts.dirty || tex_out.is_none() {
            let high_quality = !moving && opts.refine_timer <= 0.0;
            let mut rgba = rasterize_scene(model, opts, target_w, target_h, p, high_quality);
            if opts.anti_aliasing {
                rgba = apply_fxaa_parallel(&rgba, target_w, target_h);
            }
            let ci = ColorImage::from_rgba_unmultiplied([target_w as usize, target_h as usize], &rgba);
            let handle = ui.ctx().load_texture(
                format!("ufo_3d_vp_{:?}", ui.id()),
                ci,
                TextureOptions::LINEAR,
            );
            *tex_out = Some(handle);
            opts.last_buf_size = (target_w, target_h);
            opts.last_canvas_aspect = canvas_aspect;
            opts.dirty = false;
        }

        if let Some(ref tex) = tex_out {
            painter.image(
                tex.id(),
                canvas_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    // 6. Optional decode notice banner (top-left)
    if let Some(ref notice) = model.decode_notice {
        let pill_rect = Rect::from_min_size(
            Pos2::new(canvas_rect.left() + 14.0, canvas_rect.top() + 14.0),
            Vec2::new((canvas_rect.width() - 150.0).clamp(180.0, 520.0), 28.0),
        );
        painter.rect(
            pill_rect,
            CornerRadius::same(8),
            p.bg_surface.gamma_multiply(0.9),
            Stroke::new(1.0, p.accent),
            egui::StrokeKind::Inside,
        );
        painter.text(
            Pos2::new(pill_rect.left() + 10.0, pill_rect.center().y),
            egui::Align2::LEFT_CENTER,
            notice,
            FontId::monospace(10.5),
            p.text_primary,
        );
    }

    // 7. Interactive 3D ViewCube + Rotate CCW / CW + Ortho / Persp Controls
    render_viewcube_widget(ui, cube_panel_rect, opts, p);
}

/// Real-time multi-threaded FXAA (Fast Approximate Anti-Aliasing).
/// Smooths jagged silhouette and specular edges in ~0.8ms on EVERY frame (even while orbiting!).
fn apply_fxaa_parallel(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    if w < 4 || h < 4 {
        return src.to_vec();
    }
    let wu = w as usize;
    let hu = h as usize;
    let mut dst = src.to_vec();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16);
    let band_rows = (hu + threads - 1) / threads;
    let row_bytes = wu * 4;

    #[inline]
    fn luma(px: &[u8], off: usize) -> f32 {
        (px[off] as f32 * 0.299 + px[off + 1] as f32 * 0.587 + px[off + 2] as f32 * 0.114)
            * (1.0 / 255.0)
    }

    std::thread::scope(|scope| {
        for (band_idx, dst_band) in dst.chunks_mut(band_rows * row_bytes).enumerate() {
            let y_start = band_idx * band_rows;
            let y_end = (y_start + dst_band.len() / row_bytes).min(hu);
            scope.spawn(move || {
                for y in y_start..y_end {
                    if y == 0 || y + 1 >= hu {
                        continue;
                    }
                    let local_row = (y - y_start) * row_bytes;
                    let row_m = y * row_bytes;
                    let row_n = (y - 1) * row_bytes;
                    let row_s = (y + 1) * row_bytes;
                    for x in 1..(wu - 1) {
                        let o = row_m + x * 4;
                        let o_n = row_n + x * 4;
                        let o_s = row_s + x * 4;
                        let o_w = o - 4;
                        let o_e = o + 4;

                        let lm = luma(src, o);
                        let ln = luma(src, o_n);
                        let ls = luma(src, o_s);
                        let lw = luma(src, o_w);
                        let le = luma(src, o_e);

                        let lmin = lm.min(ln).min(ls).min(lw).min(le);
                        let lmax = lm.max(ln).max(ls).max(lw).max(le);
                        let range = lmax - lmin;
                        if range < 0.045_f32.max(lmax * 0.11) {
                            continue;
                        }

                        let l_nw = luma(src, row_n + (x - 1) * 4);
                        let l_ne = luma(src, row_n + (x + 1) * 4);
                        let l_sw = luma(src, row_s + (x - 1) * 4);
                        let l_se = luma(src, row_s + (x + 1) * 4);

                        let edge_h = (l_nw + l_ne - 2.0 * ln).abs()
                            + 2.0 * (lw + le - 2.0 * lm).abs()
                            + (l_sw + l_se - 2.0 * ls).abs();
                        let edge_v = (l_nw + l_sw - 2.0 * lw).abs()
                            + 2.0 * (ln + ls - 2.0 * lm).abs()
                            + (l_ne + l_se - 2.0 * le).abs();

                        let is_horiz = edge_h >= edge_v;
                        let (step_a, step_b, grad_a, grad_b) = if is_horiz {
                            (o_n, o_s, (ln - lm).abs(), (ls - lm).abs())
                        } else {
                            (o_w, o_e, (lw - lm).abs(), (le - lm).abs())
                        };
                        let neighbor = if grad_a >= grad_b { step_a } else { step_b };

                        let avg_n = (ln + ls + lw + le) * 0.25;
                        let subpix = ((avg_n - lm).abs() / range).clamp(0.0, 1.0);
                        let blend = (subpix * subpix * (3.0 - 2.0 * subpix) * 0.72).clamp(0.18, 0.72);
                        let inv = 1.0 - blend;

                        let d = local_row + x * 4;
                        dst_band[d] = (src[o] as f32 * inv + src[neighbor] as f32 * blend) as u8;
                        dst_band[d + 1] =
                            (src[o + 1] as f32 * inv + src[neighbor + 1] as f32 * blend) as u8;
                        dst_band[d + 2] =
                            (src[o + 2] as f32 * inv + src[neighbor + 2] as f32 * blend) as u8;
                        dst_band[d + 3] = 255;
                    }
                }
            });
        }
    });

    dst
}

// ============================================================================
// Core PBR + Smooth-Normal + Perspective-Correct 3D Rasterizer
// ============================================================================

struct BlendTri {
    mesh_idx: usize,
    tri_idx: usize,
    avg_z: f32,
}

fn rasterize_scene(
    model: &LoadedModel3D,
    opts: &Model3DViewOptions,
    w: u32,
    h: u32,
    p: &Palette,
    high_quality: bool,
) -> Vec<u8> {
    let wf = w as f32;
    let hf = h as f32;
    let px_count = (w as usize) * (h as usize);
    let mut fb = vec![0u8; px_count * 4];
    let mut zbuf = vec![f32::INFINITY; px_count];

    // Studio gradient background synced live to active theme colors
    let bg = p.bg_canvas;
    let bg_alt = p.bg_surface;
    for y in 0..h {
        let t = y as f32 / hf.max(1.0);
        let r = (bg.r() as f32 * (1.0 - t * 0.35) + bg_alt.r() as f32 * (t * 0.35)) as u8;
        let g = (bg.g() as f32 * (1.0 - t * 0.35) + bg_alt.g() as f32 * (t * 0.35)) as u8;
        let b = (bg.b() as f32 * (1.0 - t * 0.35) + bg_alt.b() as f32 * (t * 0.35)) as u8;
        let row = (y as usize) * (w as usize) * 4;
        for x in 0..(w as usize) {
            let o = row + x * 4;
            fb[o] = r;
            fb[o + 1] = g;
            fb[o + 2] = b;
            fb[o + 3] = 255;
        }
    }

    let cam = CameraBasis::from_opts(opts, wf, hf);
    let inv_r = 1.0 / model.radius.max(0.001);
    let center = model.center;
    let norm_pt = |pt: [f32; 3]| -> [f32; 3] {
        [
            (pt[0] - center[0]) * inv_r,
            (pt[1] - center[1]) * inv_r,
            (pt[2] - center[2]) * inv_r,
        ]
    };

    // 1. Optional 3D Floor Grid
    if opts.show_grid {
        let grid_col = [p.border_strong.r(), p.border_strong.g(), p.border_strong.b()];
        let floor_y = (model.bounds_min[1] - center[1]) * inv_r;
        let floor_y = floor_y.clamp(-1.35, -0.05);
        for i in -6..=6 {
            let v = i as f32 * 0.32;
            let col = if i == 0 {
                [p.accent.r(), p.accent.g(), p.accent.b()]
            } else {
                grid_col
            };
            let alpha = if i == 0 { 0.48 } else { 0.22 };
            if let (Some(a), Some(b)) = (
                cam.project([v, floor_y, -1.92]),
                cam.project([v, floor_y, 1.92]),
            ) {
                draw_line_blend(&mut fb, &mut zbuf, w, h, a, b, col, alpha, false);
            }
            if let (Some(a), Some(b)) = (
                cam.project([-1.92, floor_y, v]),
                cam.project([1.92, floor_y, v]),
            ) {
                draw_line_blend(&mut fb, &mut zbuf, w, h, a, b, col, alpha, false);
            }
        }
    }

    // 2. Evaluate animation pose (world matrices + morph weights)
    let (world_mats, anim_morphs) = evaluate_node_pose(model, opts.active_anim, opts.anim_time);

    // 3. Render Full-Color 3D Gaussian Splats if present
    if !model.splats.is_empty() && opts.shading != ShadingMode::SkeletonOnly {
        render_gaussian_splats(
            &model.splats,
            &cam,
            center,
            inv_r,
            opts.shading == ShadingMode::Points,
            opts.splat_size_scale,
            &mut fb,
            w,
            h,
        );
    }

    // 4. Render Meshes (Opaque + Alpha-Mask pass, then sorted Alpha-Blend pass)
    if !model.meshes.is_empty() && opts.shading != ShadingMode::SkeletonOnly {
        let accent = [p.accent.r(), p.accent.g(), p.accent.b()];
        let default_mat = Material3D::default();

        // Precompute transformed positions, world normals & projected coords for each mesh
        struct MeshCache {
            world_pos: Vec<[f32; 3]>,
            world_nrm: Vec<[f32; 3]>,
            corner_nrm: Vec<[f32; 3]>,
            proj: Vec<Option<(f32, f32, f32)>>,
            neg_scale: bool,
        }
        let mut caches: Vec<MeshCache> = Vec::with_capacity(model.meshes.len());
        let mut blend_tris: Vec<BlendTri> = Vec::new();

        for (mesh_idx, mesh) in model.meshes.iter().enumerate() {
            let (anim_pos, anim_nrm, anim_corner_nrm, neg_scale) = compute_mesh_geometry(
                mesh,
                model,
                &world_mats,
                &anim_morphs,
                opts.active_anim,
                opts.anim_time,
                opts.auto_smooth,
            );
            let n_verts = anim_pos.len();
            let mut proj = Vec::with_capacity(n_verts);
            let mut norm_pos = Vec::with_capacity(n_verts);
            for &pos in &anim_pos {
                let wp = norm_pt(pos);
                norm_pos.push(wp);
                proj.push(cam.project(wp));
            }
            caches.push(MeshCache {
                world_pos: norm_pos,
                world_nrm: anim_nrm,
                corner_nrm: anim_corner_nrm,
                proj,
                neg_scale,
            });

            let mc = &caches[mesh_idx];
            if n_verts == 0 {
                continue;
            }
            let mat = mesh
                .material_idx
                .and_then(|i| model.materials.get(i))
                .unwrap_or(&default_mat);

            // Points primitive or Points shading mode
            if opts.shading == ShadingMode::Points
                || mesh.primitive_mode == PrimitiveMode3D::Points
            {
                let pt_rad = if n_verts > 60_000 { 0i32 } else { 1i32 };
                let tex_idx = opts.override_tex.or(mat.diffuse_tex);
                let active_tex = tex_idx.and_then(|i| model.textures.get(i));
                for vi in 0..n_verts {
                    if let Some((sx, sy, sz)) = mc.proj[vi] {
                        let col = if let Some(vc) = mesh.colors.get(vi) {
                            [vc[0], vc[1], vc[2]]
                        } else if let (Some(tex), Some(uv)) = (active_tex, mesh.uvs.get(vi)) {
                            let tc = tex.sample(uv[0], uv[1]);
                            [tc[0], tc[1], tc[2]]
                        } else {
                            let n = mc.world_nrm.get(vi).copied().unwrap_or([0.0, 1.0, 0.0]);
                            let l = (0.35 + 0.65 * dot3(n, normalize3([0.55, 0.78, 0.65])).max(0.0))
                                .clamp(0.25, 1.0);
                            [
                                (mat.base_color[0] * l * 255.0).clamp(0.0, 255.0) as u8,
                                (mat.base_color[1] * l * 255.0).clamp(0.0, 255.0) as u8,
                                (mat.base_color[2] * l * 255.0).clamp(0.0, 255.0) as u8,
                            ]
                        };
                        plot_point(&mut fb, &mut zbuf, w, h, sx as i32, sy as i32, sz, col, pt_rad);
                    }
                }
                continue;
            }

            // Lines primitive (glTF Lines / LineLoop / LineStrip)
            if mesh.primitive_mode == PrimitiveMode3D::Lines {
                let line_col = [
                    (mat.base_color[0] * 255.0).clamp(0.0, 255.0) as u8,
                    (mat.base_color[1] * 255.0).clamp(0.0, 255.0) as u8,
                    (mat.base_color[2] * 255.0).clamp(0.0, 255.0) as u8,
                ];
                for seg in mesh.indices.chunks_exact(2) {
                    let (i0, i1) = (seg[0] as usize, seg[1] as usize);
                    if i0 < n_verts && i1 < n_verts {
                        if let (Some(p0), Some(p1)) = (mc.proj[i0], mc.proj[i1]) {
                            let c = mesh
                                .colors
                                .get(i0)
                                .map(|vc| [vc[0], vc[1], vc[2]])
                                .unwrap_or(line_col);
                            draw_line_blend(&mut fb, &mut zbuf, w, h, p0, p1, c, 0.92, true);
                        }
                    }
                }
                continue;
            }

            // Triangle primitives
            let is_blend = opts.shading == ShadingMode::Textured
                && matches!(mat.alpha_mode, AlphaMode3D::Blend);
            let n_tris = mesh.indices.len() / 3;

            if matches!(opts.shading, ShadingMode::Textured | ShadingMode::Solid) && !is_blend {
                // Collect visible opaque triangles for multi-threaded horizontal-band rasterization
                let mut band_tris: Vec<(usize, i32, i32, (f32, f32, f32), (f32, f32, f32), (f32, f32, f32))> =
                    Vec::with_capacity(n_tris);
                for t in 0..n_tris {
                    let i0 = mesh.indices[t * 3] as usize;
                    let i1 = mesh.indices[t * 3 + 1] as usize;
                    let i2 = mesh.indices[t * 3 + 2] as usize;
                    if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
                        continue;
                    }
                    let (Some(p0), Some(p1), Some(p2)) = (mc.proj[i0], mc.proj[i1], mc.proj[i2]) else {
                        continue;
                    };
                    let min_x = p0.0.min(p1.0).min(p2.0);
                    let max_x = p0.0.max(p1.0).max(p2.0);
                    let min_y = p0.1.min(p1.1).min(p2.1);
                    let max_y = p0.1.max(p1.1).max(p2.1);
                    if max_x < 0.0 || min_x >= wf || max_y < 0.0 || min_y >= hf {
                        continue;
                    }
                    let y0 = min_y.floor().max(0.0) as i32;
                    let y1 = max_y.ceil().min((h - 1) as f32) as i32;
                    band_tris.push((t, y0, y1, p0, p1, p2));
                }

                if !band_tris.is_empty() {
                    let threads = std::thread::available_parallelism()
                        .map(|n| n.get())
                        .unwrap_or(4)
                        .clamp(1, 16);
                    let band_rows = ((h as usize) + threads - 1) / threads;
                    let row_px = w as usize;
                    let row_bytes = row_px * 4;
                    let tris_ref = &band_tris;
                    let mc_ref = mc;

                    std::thread::scope(|scope| {
                        let fb_chunks = fb.chunks_mut(band_rows * row_bytes);
                        let z_chunks = zbuf.chunks_mut(band_rows * row_px);
                        for (band_idx, (fb_band, z_band)) in fb_chunks.zip(z_chunks).enumerate() {
                            let by0 = (band_idx * band_rows) as i32;
                            let by1 = (by0 + (z_band.len() / row_px) as i32 - 1).min(h as i32 - 1);
                            scope.spawn(move || {
                                for &(t, ty0, ty1, p0, p1, p2) in tris_ref {
                                    if ty1 < by0 || ty0 > by1 {
                                        continue;
                                    }
                                    render_triangle_dispatch_band(
                                        fb_band,
                                        z_band,
                                        w,
                                        h,
                                        by0,
                                        by1,
                                        mesh,
                                        mat,
                                        model,
                                        opts,
                                        &cam,
                                        &mc_ref.world_pos,
                                        &mc_ref.world_nrm,
                                        &mc_ref.corner_nrm,
                                        mc_ref.neg_scale,
                                        t,
                                        p0,
                                        p1,
                                        p2,
                                        accent,
                                        high_quality,
                                        false,
                                    );
                                }
                            });
                        }
                    });
                }
                continue;
            }

            for t in 0..n_tris {
                let i0 = mesh.indices[t * 3] as usize;
                let i1 = mesh.indices[t * 3 + 1] as usize;
                let i2 = mesh.indices[t * 3 + 2] as usize;
                if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
                    continue;
                }
                let (Some(p0), Some(p1), Some(p2)) = (mc.proj[i0], mc.proj[i1], mc.proj[i2]) else {
                    continue;
                };

                // Screen-space bounding box cull
                let min_x = p0.0.min(p1.0).min(p2.0);
                let max_x = p0.0.max(p1.0).max(p2.0);
                let min_y = p0.1.min(p1.1).min(p2.1);
                let max_y = p0.1.max(p1.1).max(p2.1);
                if max_x < 0.0 || min_x >= wf || max_y < 0.0 || min_y >= hf {
                    continue;
                }

                if is_blend {
                    blend_tris.push(BlendTri {
                        mesh_idx,
                        tri_idx: t,
                        avg_z: (p0.2 + p1.2 + p2.2) * 0.3333,
                    });
                    continue;
                }

                render_triangle_dispatch(
                    &mut fb,
                    &mut zbuf,
                    w,
                    h,
                    mesh,
                    mat,
                    model,
                    opts,
                    &cam,
                    &mc.world_pos,
                    &mc.world_nrm,
                    &mc.corner_nrm,
                    mc.neg_scale,
                    t,
                    p0,
                    p1,
                    p2,
                    accent,
                    high_quality,
                    false,
                );
            }
        }

        // Back-to-front translucent pass (AlphaMode::Blend)
        if !blend_tris.is_empty() {
            blend_tris.sort_by(|a, b| {
                b.avg_z
                    .partial_cmp(&a.avg_z)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for bt in blend_tris {
                let mesh = &model.meshes[bt.mesh_idx];
                let mc = &caches[bt.mesh_idx];
                let mat = mesh
                    .material_idx
                    .and_then(|i| model.materials.get(i))
                    .unwrap_or(&default_mat);
                let i0 = mesh.indices[bt.tri_idx * 3] as usize;
                let i1 = mesh.indices[bt.tri_idx * 3 + 1] as usize;
                let i2 = mesh.indices[bt.tri_idx * 3 + 2] as usize;
                if let (Some(p0), Some(p1), Some(p2)) = (mc.proj[i0], mc.proj[i1], mc.proj[i2]) {
                    render_triangle_dispatch(
                        &mut fb,
                        &mut zbuf,
                        w,
                        h,
                        mesh,
                        mat,
                        model,
                        opts,
                        &cam,
                        &mc.world_pos,
                        &mc.world_nrm,
                        &mc.corner_nrm,
                        mc.neg_scale,
                        bt.tri_idx,
                        p0,
                        p1,
                        p2,
                        accent,
                        high_quality,
                        true,
                    );
                }
            }
        }
    }

    // 5. Render Skeleton (when SkeletonOnly is selected)
    if opts.shading == ShadingMode::SkeletonOnly && !model.nodes.is_empty() {
        let bone_col = [p.accent.r(), p.accent.g(), p.accent.b()];
        let joint_col = [255, 255, 255];
        let any_joints = model.nodes.iter().any(|n| n.is_joint);

        for (ni, node) in model.nodes.iter().enumerate() {
            if any_joints && !node.is_joint {
                continue;
            }
            let cur_w = world_mats.get(ni).copied().unwrap_or(MAT4_ID);
            let cur_p = norm_pt([cur_w[3][0], cur_w[3][1], cur_w[3][2]]);
            if let Some(sp) = cam.project(cur_p) {
                if let Some(pi) = node.parent {
                    if !any_joints || model.nodes.get(pi).map_or(false, |pn| pn.is_joint) {
                        let par_w = world_mats.get(pi).copied().unwrap_or(MAT4_ID);
                        let par_p = norm_pt([par_w[3][0], par_w[3][1], par_w[3][2]]);
                        if let Some(pp) = cam.project(par_p) {
                            draw_thick_line(&mut fb, w, h, pp, sp, bone_col);
                        }
                    }
                }
                plot_circle(&mut fb, w, h, sp.0 as i32, sp.1 as i32, 4, bone_col);
                plot_circle(&mut fb, w, h, sp.0 as i32, sp.1 as i32, 2, joint_col);
            }
        }
    }

    fb
}

#[allow(clippy::too_many_arguments)]
fn render_triangle_dispatch(
    fb: &mut [u8],
    zbuf: &mut [f32],
    w: u32,
    h: u32,
    mesh: &SubMesh,
    mat: &Material3D,
    model: &LoadedModel3D,
    opts: &Model3DViewOptions,
    cam: &CameraBasis,
    world_pos: &[[f32; 3]],
    world_nrm: &[[f32; 3]],
    corner_nrm: &[[f32; 3]],
    neg_scale: bool,
    tri_idx: usize,
    p0: (f32, f32, f32),
    p1: (f32, f32, f32),
    p2: (f32, f32, f32),
    accent: [u8; 3],
    high_quality: bool,
    is_blend: bool,
) {
    render_triangle_dispatch_band(
        fb,
        zbuf,
        w,
        h,
        0,
        h as i32 - 1,
        mesh,
        mat,
        model,
        opts,
        cam,
        world_pos,
        world_nrm,
        corner_nrm,
        neg_scale,
        tri_idx,
        p0,
        p1,
        p2,
        accent,
        high_quality,
        is_blend,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_triangle_dispatch_band(
    fb: &mut [u8],
    zbuf: &mut [f32],
    w: u32,
    h: u32,
    band_y0: i32,
    band_y1: i32,
    mesh: &SubMesh,
    mat: &Material3D,
    model: &LoadedModel3D,
    opts: &Model3DViewOptions,
    cam: &CameraBasis,
    world_pos: &[[f32; 3]],
    world_nrm: &[[f32; 3]],
    corner_nrm: &[[f32; 3]],
    neg_scale: bool,
    tri_idx: usize,
    p0: (f32, f32, f32),
    p1: (f32, f32, f32),
    p2: (f32, f32, f32),
    accent: [u8; 3],
    high_quality: bool,
    is_blend: bool,
) {
    let i0 = mesh.indices[tri_idx * 3] as usize;
    let i1 = mesh.indices[tri_idx * 3 + 1] as usize;
    let i2 = mesh.indices[tri_idx * 3 + 2] as usize;

    // Signed screen-space area (with Y down, CCW front-facing triangles have area < 0)
    let area = edge_fn((p0.0, p0.1), (p1.0, p1.1), (p2.0, p2.1));
    if area.abs() < 0.15 {
        return;
    }

    match opts.shading {
        ShadingMode::Wireframe => {
            draw_line_blend(fb, zbuf, w, h, p0, p1, accent, 0.88, true);
            draw_line_blend(fb, zbuf, w, h, p1, p2, accent, 0.88, true);
            draw_line_blend(fb, zbuf, w, h, p2, p0, accent, 0.88, true);
            return;
        }
        ShadingMode::XRay => {
            let fnrm = tri_normal(world_pos[i0], world_pos[i1], world_pos[i2]);
            let view_dot = dot3(fnrm, cam.forward).abs();
            let fresnel = (1.0 - view_dot).powf(1.6).clamp(0.12, 0.92);
            rasterize_tri_xray(fb, w, h, p0, p1, p2, accent, fresnel * 0.36);
            return;
        }
        ShadingMode::Points | ShadingMode::SkeletonOnly => return,
        ShadingMode::Textured | ShadingMode::Solid => {}
    }

    // Backface detection (accounting for negative scale transforms like NegativeScaleTest)
    let is_front = if neg_scale { area > 0.0 } else { area < 0.0 };
    if !is_front && !mat.double_sided && !is_blend {
        // Cull single-sided backfaces on closed meshes, but keep rendering if normal points toward cam
        let fnrm = tri_normal(world_pos[i0], world_pos[i1], world_pos[i2]);
        let oriented = if neg_scale { scale3(fnrm, -1.0) } else { fnrm };
        if dot3(oriented, cam.forward) > 0.15 {
            return;
        }
    }

    // Gather smooth per-vertex normals (auto-smooth corner normals if present, else vertex normals)
    let (mut n0, mut n1, mut n2) = if corner_nrm.len() == mesh.indices.len() {
        (
            corner_nrm[tri_idx * 3],
            corner_nrm[tri_idx * 3 + 1],
            corner_nrm[tri_idx * 3 + 2],
        )
    } else {
        (
            world_nrm.get(i0).copied().unwrap_or([0.0, 1.0, 0.0]),
            world_nrm.get(i1).copied().unwrap_or([0.0, 1.0, 0.0]),
            world_nrm.get(i2).copied().unwrap_or([0.0, 1.0, 0.0]),
        )
    };
    if !is_front && mat.double_sided {
        n0 = scale3(n0, -1.0);
        n1 = scale3(n1, -1.0);
        n2 = scale3(n2, -1.0);
    }

    let uv0_a = mesh.uvs.get(i0).copied().unwrap_or([0.0, 0.0]);
    let uv1_a = mesh.uvs.get(i1).copied().unwrap_or([0.0, 0.0]);
    let uv2_a = mesh.uvs.get(i2).copied().unwrap_or([0.0, 0.0]);

    let uv0_b = mesh.uvs1.get(i0).copied().unwrap_or(uv0_a);
    let uv1_b = mesh.uvs1.get(i1).copied().unwrap_or(uv1_a);
    let uv2_b = mesh.uvs1.get(i2).copied().unwrap_or(uv2_a);

    let has_vc = mesh.colors.len() == mesh.positions.len() && opts.shading == ShadingMode::Textured;
    let c0 = if has_vc {
        rgba_u8_to_f32(mesh.colors[i0])
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };
    let c1 = if has_vc {
        rgba_u8_to_f32(mesh.colors[i1])
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };
    let c2 = if has_vc {
        rgba_u8_to_f32(mesh.colors[i2])
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };

    let solid_mode = opts.shading == ShadingMode::Solid;
    let base_tex: Option<&Texture3D> = if solid_mode {
        None
    } else {
        opts.override_tex
            .or(mat.diffuse_tex)
            .and_then(|ti| model.textures.get(ti))
    };
    let mr_tex: Option<&Texture3D> = if solid_mode {
        None
    } else {
        mat.metallic_roughness_tex
            .and_then(|ti| model.textures.get(ti))
    };
    let occ_tex: Option<&Texture3D> = if solid_mode {
        None
    } else {
        mat.occlusion_tex.and_then(|ti| model.textures.get(ti))
    };
    let em_tex: Option<&Texture3D> = if solid_mode {
        None
    } else {
        mat.emissive_tex.and_then(|ti| model.textures.get(ti))
    };

    rasterize_tri_pbr(
        fb,
        zbuf,
        w,
        h,
        band_y0,
        band_y1,
        p0,
        p1,
        p2,
        area,
        cam,
        n0,
        n1,
        n2,
        uv0_a,
        uv1_a,
        uv2_a,
        uv0_b,
        uv1_b,
        uv2_b,
        c0,
        c1,
        c2,
        mat,
        base_tex,
        mr_tex,
        occ_tex,
        em_tex,
        solid_mode,
        high_quality,
        is_blend,
    );
}

#[inline]
fn rgba_u8_to_f32(c: [u8; 4]) -> [f32; 4] {
    [
        c[0] as f32 * (1.0 / 255.0),
        c[1] as f32 * (1.0 / 255.0),
        c[2] as f32 * (1.0 / 255.0),
        c[3] as f32 * (1.0 / 255.0),
    ]
}

#[inline]
fn srgb_to_linear(v: f32) -> f32 {
    v * v // fast gamma 2.0 approximation for real-time PBR
}

#[inline]
fn linear_to_srgb_u8(v: f32) -> u8 {
    // ACES-like filmic rolloff + gamma 2.0 encode
    let mapped = (v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14);
    (mapped.clamp(0.0, 1.0).sqrt() * 255.0) as u8
}

/// Perspective-correct, smooth-normal Cook-Torrance/GGX PBR triangle rasterizer.
#[allow(clippy::too_many_arguments)]
fn rasterize_tri_pbr(
    fb: &mut [u8],
    zbuf: &mut [f32],
    w: u32,
    h: u32,
    band_y0: i32,
    band_y1: i32,
    p0: (f32, f32, f32),
    p1: (f32, f32, f32),
    p2: (f32, f32, f32),
    area: f32,
    cam: &CameraBasis,
    n0: [f32; 3],
    n1: [f32; 3],
    n2: [f32; 3],
    uv0_a: [f32; 2],
    uv1_a: [f32; 2],
    uv2_a: [f32; 2],
    uv0_b: [f32; 2],
    uv1_b: [f32; 2],
    uv2_b: [f32; 2],
    c0: [f32; 4],
    c1: [f32; 4],
    c2: [f32; 4],
    mat: &Material3D,
    base_tex: Option<&Texture3D>,
    mr_tex: Option<&Texture3D>,
    occ_tex: Option<&Texture3D>,
    em_tex: Option<&Texture3D>,
    solid_mode: bool,
    high_quality: bool,
    is_blend: bool,
) {
    let inv_area = 1.0 / area;
    let x0 = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as i32;
    let x1 = p0.0.max(p1.0).max(p2.0).ceil().min((w - 1) as f32) as i32;
    let y0 = (p0.1.min(p1.1).min(p2.1).floor().max(0.0) as i32).max(band_y0);
    let y1 = (p0.1.max(p1.1).max(p2.1).ceil().min((h - 1) as f32) as i32).min(band_y1);
    if y0 > y1 || x0 > x1 {
        return;
    }

    let inv_z0 = if cam.ortho { 1.0 } else { 1.0 / p0.2.max(0.04) };
    let inv_z1 = if cam.ortho { 1.0 } else { 1.0 / p1.2.max(0.04) };
    let inv_z2 = if cam.ortho { 1.0 } else { 1.0 / p2.2.max(0.04) };

    let view_dir = normalize3(scale3(cam.forward, -1.0));
    let key_dir = normalize3([0.52, 0.78, 0.58]);
    let fill_dir = normalize3([-0.68, 0.25, -0.45]);
    let half_key = normalize3(add3(key_dir, view_dir));

    let base_f = if solid_mode {
        [0.72, 0.76, 0.82, 1.0]
    } else {
        mat.base_color
    };
    let alpha_mask = match mat.alpha_mode {
        AlphaMode3D::Mask(c) if !solid_mode => Some(c),
        _ => None,
    };

    // Incremental barycentric step deltas (eliminates per-pixel edge_fn overhead!)
    let db0_dx = (p2.1 - p1.1) * inv_area;
    let db1_dx = (p0.1 - p2.1) * inv_area;
    let db0_dy = -(p2.0 - p1.0) * inv_area;
    let db1_dy = -(p0.0 - p2.0) * inv_area;

    let start_px = x0 as f32 + 0.5;
    let start_py = y0 as f32 + 0.5;
    let mut row_b0 = edge_fn((p1.0, p1.1), (p2.0, p2.1), (start_px, start_py)) * inv_area;
    let mut row_b1 = edge_fn((p2.0, p2.1), (p0.0, p0.1), (start_px, start_py)) * inv_area;

    for y in y0..=y1 {
        let row = ((y - band_y0) as usize) * (w as usize);
        let mut b0 = row_b0;
        let mut b1 = row_b1;
        row_b0 += db0_dy;
        row_b1 += db1_dy;
        for x in x0..=x1 {
            let b2 = 1.0 - b0 - b1;
            let cur_b0 = b0;
            let cur_b1 = b1;
            b0 += db0_dx;
            b1 += db1_dx;
            if cur_b0 < 0.0 || cur_b1 < 0.0 || b2 < 0.0 {
                continue;
            }
            let b0 = cur_b0;
            let b1 = cur_b1;

            // Perspective-correct weights
            let (pw0, pw1, pw2, z) = if cam.ortho {
                let z = b0 * p0.2 + b1 * p1.2 + b2 * p2.2;
                (b0, b1, b2, z)
            } else {
                let w0 = b0 * inv_z0;
                let w1 = b1 * inv_z1;
                let w2 = b2 * inv_z2;
                let wsum = (w0 + w1 + w2).max(1e-8);
                let inv_wsum = 1.0 / wsum;
                (w0 * inv_wsum, w1 * inv_wsum, w2 * inv_wsum, inv_wsum)
            };

            let idx = row + x as usize;
            if z >= zbuf[idx] {
                continue;
            }

            let uva = [
                pw0 * uv0_a[0] + pw1 * uv1_a[0] + pw2 * uv2_a[0],
                pw0 * uv0_a[1] + pw1 * uv1_a[1] + pw2 * uv2_a[1],
            ];
            let uvb = [
                pw0 * uv0_b[0] + pw1 * uv1_b[0] + pw2 * uv2_b[0],
                pw0 * uv0_b[1] + pw1 * uv1_b[1] + pw2 * uv2_b[1],
            ];

            // Vertex color * base color factor
            let mut ar = base_f[0] * (pw0 * c0[0] + pw1 * c1[0] + pw2 * c2[0]);
            let mut ag = base_f[1] * (pw0 * c0[1] + pw1 * c1[1] + pw2 * c2[1]);
            let mut ab = base_f[2] * (pw0 * c0[2] + pw1 * c1[2] + pw2 * c2[2]);
            let mut alpha = base_f[3] * (pw0 * c0[3] + pw1 * c1[3] + pw2 * c2[3]);

            if let Some(tex) = base_tex {
                let raw_uv = if mat.base_color_tf.tex_coord == 1 { uvb } else { uva };
                let uv = mat.base_color_tf.apply(raw_uv);
                let tc = if high_quality {
                    tex.sample_bilinear(uv[0], uv[1])
                } else {
                    rgba_u8_to_f32(tex.sample(uv[0], uv[1]))
                };
                ar *= srgb_to_linear(tc[0]);
                ag *= srgb_to_linear(tc[1]);
                ab *= srgb_to_linear(tc[2]);
                alpha *= tc[3];
            } else {
                ar = srgb_to_linear(ar);
                ag = srgb_to_linear(ag);
                ab = srgb_to_linear(ab);
            }

            if let Some(cutoff) = alpha_mask {
                if alpha < cutoff {
                    continue;
                }
            }
            if is_blend && alpha < 0.015 {
                continue;
            }

            let (out_r, out_g, out_b) = if mat.unlit && !solid_mode {
                (
                    (ar.clamp(0.0, 1.0).sqrt() * 255.0) as u8,
                    (ag.clamp(0.0, 1.0).sqrt() * 255.0) as u8,
                    (ab.clamp(0.0, 1.0).sqrt() * 255.0) as u8,
                )
            } else {
                // Smooth interpolated normal
                let n = normalize3([
                    pw0 * n0[0] + pw1 * n1[0] + pw2 * n2[0],
                    pw0 * n0[1] + pw1 * n1[1] + pw2 * n2[1],
                    pw0 * n0[2] + pw1 * n1[2] + pw2 * n2[2],
                ]);

                let mut metallic = if solid_mode { 0.08 } else { mat.metallic };
                let mut roughness = if solid_mode { 0.48 } else { mat.roughness };
                if let Some(mtex) = mr_tex {
                    let raw_uv = if mat.mr_tf.tex_coord == 1 { uvb } else { uva };
                    let uv = mat.mr_tf.apply(raw_uv);
                    let ms = mtex.sample(uv[0], uv[1]);
                    roughness *= ms[1] as f32 * (1.0 / 255.0);
                    metallic *= ms[2] as f32 * (1.0 / 255.0);
                }
                roughness = roughness.clamp(0.06, 1.0);
                metallic = metallic.clamp(0.0, 1.0);

                let mut ao = 1.0f32;
                if let Some(otex) = occ_tex {
                    let raw_uv = if mat.occlusion_tf.tex_coord == 1 { uvb } else { uva };
                    let uv = mat.occlusion_tf.apply(raw_uv);
                    let os = otex.sample(uv[0], uv[1])[0] as f32 * (1.0 / 255.0);
                    ao = 1.0 + mat.occlusion_strength * (os - 1.0);
                }

                // Studio 3-point + GGX specular + Hemisphere IBL
                let ndotl = dot3(n, key_dir).max(0.0);
                let ndotf = dot3(n, fill_dir).max(0.0);
                let ndotv = dot3(n, view_dir).abs().max(0.001);
                let ndoth = dot3(n, half_key).max(0.0);

                // GGX-style specular highlight
                let a2 = roughness * roughness;
                let a4 = a2 * a2;
                let denom = ndoth * ndoth * (a4 - 1.0) + 1.0;
                let spec_d = a4 / (std::f32::consts::PI * denom * denom).max(1e-4);
                let spec_k = (spec_d * 0.28 * ndotl).min(4.0);

                // Schlick Fresnel F0
                let f0_r = 0.04 * (1.0 - metallic) + ar * metallic;
                let f0_g = 0.04 * (1.0 - metallic) + ag * metallic;
                let f0_b = 0.04 * (1.0 - metallic) + ab * metallic;
                let omv = 1.0 - ndotv; let omv2 = omv * omv; let fres = omv2 * omv2;
                let fr = f0_r + (1.0 - f0_r) * fres;
                let fg = f0_g + (1.0 - f0_g) * fres;
                let fb_c = f0_b + (1.0 - f0_b) * fres;

                // Procedural studio IBL reflection for metallic surfaces
                let refl_y = (2.0 * dot3(n, view_dir) * n[1] - view_dir[1]).clamp(-1.0, 1.0);
                let ibl_sky = 0.22 + 0.55 * (refl_y * 0.5 + 0.5);
                let ibl_spec = ibl_sky * (1.0 - roughness * 0.72);

                let diff_scale = (1.0 - metallic) * (0.28 * ao + 0.85 * ndotl + 0.28 * ndotf);
                let mut lr = ar * diff_scale + fr * (spec_k + ibl_spec * (0.35 + 0.65 * metallic)) * ao;
                let mut lg = ag * diff_scale + fg * (spec_k + ibl_spec * (0.35 + 0.65 * metallic)) * ao;
                let mut lb = ab * diff_scale + fb_c * (spec_k + ibl_spec * (0.35 + 0.65 * metallic)) * ao;

                // Emissive contribution
                if !solid_mode
                    && (mat.emissive_factor[0] > 0.0
                        || mat.emissive_factor[1] > 0.0
                        || mat.emissive_factor[2] > 0.0)
                {
                    let (mut er, mut eg, mut eb) = (
                        mat.emissive_factor[0],
                        mat.emissive_factor[1],
                        mat.emissive_factor[2],
                    );
                    if let Some(etex) = em_tex {
                        let raw_uv = if mat.emissive_tf.tex_coord == 1 { uvb } else { uva };
                        let uv = mat.emissive_tf.apply(raw_uv);
                        let es = rgba_u8_to_f32(etex.sample(uv[0], uv[1]));
                        er *= srgb_to_linear(es[0]);
                        eg *= srgb_to_linear(es[1]);
                        eb *= srgb_to_linear(es[2]);
                    }
                    lr += er;
                    lg += eg;
                    lb += eb;
                }

                (
                    linear_to_srgb_u8(lr),
                    linear_to_srgb_u8(lg),
                    linear_to_srgb_u8(lb),
                )
            };

            let o = idx * 4;
            if is_blend {
                let a = alpha.clamp(0.0, 1.0);
                let inv_a = 1.0 - a;
                fb[o] = (fb[o] as f32 * inv_a + out_r as f32 * a) as u8;
                fb[o + 1] = (fb[o + 1] as f32 * inv_a + out_g as f32 * a) as u8;
                fb[o + 2] = (fb[o + 2] as f32 * inv_a + out_b as f32 * a) as u8;
            } else {
                zbuf[idx] = z;
                fb[o] = out_r;
                fb[o + 1] = out_g;
                fb[o + 2] = out_b;
            }
        }
    }
}

/// Fast O(N) 1024-bucket back-to-front sorted full-color 3D Gaussian Splat renderer.
#[allow(clippy::too_many_arguments)]
fn render_gaussian_splats(
    splats: &[crate::viewers::model3d_decode::GaussianSplat],
    cam: &CameraBasis,
    center: [f32; 3],
    inv_r: f32,
    points_only: bool,
    size_scale: f32,
    fb: &mut [u8],
    w: u32,
    h: u32,
) {
    let wf = w as f32;
    let hf = h as f32;

    struct ProjSplat {
        sx: f32,
        sy: f32,
        z: f32,
        rad: f32,
        color: [u8; 3],
        alpha: f32,
    }

    let mut projected: Vec<ProjSplat> = Vec::with_capacity(splats.len().min(200_000));
    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;

    for s in splats {
        if s.alpha < 0.02 {
            continue;
        }
        let wp = [
            (s.pos[0] - center[0]) * inv_r,
            (s.pos[1] - center[1]) * inv_r,
            (s.pos[2] - center[2]) * inv_r,
        ];
        let Some((sx, sy, z)) = cam.project(wp) else {
            continue;
        };
        if sx < -24.0 || sx > wf + 24.0 || sy < -24.0 || sy > hf + 24.0 {
            continue;
        }
        let avg_scale = ((s.scale[0] + s.scale[1] + s.scale[2]) * 0.3333) * inv_r;
        let rad = if points_only {
            1.2
        } else {
            let proj_s = if cam.ortho {
                cam.fov_scale / (cam.dist * 0.85).max(0.1)
            } else {
                cam.fov_scale / z.max(0.08)
            };
            (avg_scale * proj_s * 2.2 * size_scale).clamp(1.2, 18.0)
        };
        z_min = z_min.min(z);
        z_max = z_max.max(z);
        projected.push(ProjSplat {
            sx,
            sy,
            z,
            rad,
            color: s.color,
            alpha: s.alpha,
        });
    }

    if projected.is_empty() {
        return;
    }

    const BUCKETS: usize = 1024;
    let z_span = (z_max - z_min).max(1e-4);
    let inv_span = (BUCKETS - 1) as f32 / z_span;
    let mut counts = [0usize; BUCKETS];
    for p in &projected {
        let b = (((z_max - p.z) * inv_span) as usize).min(BUCKETS - 1);
        counts[b] += 1;
    }
    let mut offsets = [0usize; BUCKETS];
    let mut acc = 0usize;
    for i in 0..BUCKETS {
        offsets[i] = acc;
        acc += counts[i];
    }
    let mut order = vec![0usize; projected.len()];
    for (idx, p) in projected.iter().enumerate() {
        let b = (((z_max - p.z) * inv_span) as usize).min(BUCKETS - 1);
        order[offsets[b]] = idx;
        offsets[b] += 1;
    }

    let wi = w as i32;
    let hi = h as i32;
    for &idx in &order {
        let sp = &projected[idx];
        let r = sp.rad.ceil() as i32;
        let cx = sp.sx as i32;
        let cy = sp.sy as i32;
        let x0 = (cx - r).max(0);
        let x1 = (cx + r).min(wi - 1);
        let y0 = (cy - r).max(0);
        let y1 = (cy + r).min(hi - 1);
        let inv_r2 = 1.0 / (sp.rad * sp.rad).max(0.5);
        let sr = sp.color[0] as f32;
        let sg = sp.color[1] as f32;
        let sb = sp.color[2] as f32;

        for y in y0..=y1 {
            let dy = (y as f32 - sp.sy) * (y as f32 - sp.sy);
            let row = (y as usize) * (w as usize) * 4;
            for x in x0..=x1 {
                let dx = x as f32 - sp.sx;
                let d2 = (dx * dx + dy) * inv_r2;
                if d2 > 1.0 {
                    continue;
                }
                let g = (-2.6 * d2).exp();
                let a = (sp.alpha * g).clamp(0.0, 0.96);
                if a < 0.015 {
                    continue;
                }
                let inv_a = 1.0 - a;
                let o = row + (x as usize) * 4;
                fb[o] = (fb[o] as f32 * inv_a + sr * a) as u8;
                fb[o + 1] = (fb[o + 1] as f32 * inv_a + sg * a) as u8;
                fb[o + 2] = (fb[o + 2] as f32 * inv_a + sb * a) as u8;
            }
        }
    }
}

// ============================================================================
// Animation (Step / Linear / CubicSpline), Morph Targets & Skinning Evaluator
// ============================================================================

fn evaluate_node_pose(
    model: &LoadedModel3D,
    active_anim: Option<usize>,
    time: f32,
) -> (Vec<[[f32; 4]; 4]>, std::collections::HashMap<usize, Vec<f32>>) {
    let n = model.nodes.len();
    let mut morph_map: std::collections::HashMap<usize, Vec<f32>> = std::collections::HashMap::new();
    if n == 0 {
        return (Vec::new(), morph_map);
    }
    let mut ts: Vec<[f32; 3]> = model.nodes.iter().map(|nd| nd.rest_t).collect();
    let mut rs: Vec<[f32; 4]> = model.nodes.iter().map(|nd| nd.rest_r).collect();
    let mut ss: Vec<[f32; 3]> = model.nodes.iter().map(|nd| nd.rest_s).collect();

    if let Some(clip) = active_anim.and_then(|i| model.animations.get(i)) {
        for ch in &clip.channels {
            if ch.node_idx >= n || ch.times.is_empty() {
                continue;
            }
            let (k0, k1, frac, dt_seg) = find_keyframe(&ch.times, time);
            let t = match ch.interp {
                AnimInterpolation3D::Step => 0.0,
                AnimInterpolation3D::Linear | AnimInterpolation3D::CubicSpline => frac,
            };
            match &ch.property {
                AnimProperty::Translation(vals) => {
                    if ch.interp == AnimInterpolation3D::CubicSpline && vals.len() >= (k1 + 1) * 3 {
                        ts[ch.node_idx] = cubic_spline3(
                            vals[k0 * 3 + 1],
                            vals[k0 * 3 + 2],
                            vals[k1 * 3 + 1],
                            vals[k1 * 3],
                            t,
                            dt_seg,
                        );
                    } else if let (Some(&a), Some(&b)) = (vals.get(k0), vals.get(k1)) {
                        ts[ch.node_idx] = lerp3(a, b, t);
                    }
                }
                AnimProperty::Rotation(vals) => {
                    if ch.interp == AnimInterpolation3D::CubicSpline && vals.len() >= (k1 + 1) * 3 {
                        rs[ch.node_idx] = normalize_quat(cubic_spline4(
                            vals[k0 * 3 + 1],
                            vals[k0 * 3 + 2],
                            vals[k1 * 3 + 1],
                            vals[k1 * 3],
                            t,
                            dt_seg,
                        ));
                    } else if let (Some(&a), Some(&b)) = (vals.get(k0), vals.get(k1)) {
                        rs[ch.node_idx] = nlerp_quat(a, b, t);
                    }
                }
                AnimProperty::Scale(vals) => {
                    if ch.interp == AnimInterpolation3D::CubicSpline && vals.len() >= (k1 + 1) * 3 {
                        ss[ch.node_idx] = cubic_spline3(
                            vals[k0 * 3 + 1],
                            vals[k0 * 3 + 2],
                            vals[k1 * 3 + 1],
                            vals[k1 * 3],
                            t,
                            dt_seg,
                        );
                    } else if let (Some(&a), Some(&b)) = (vals.get(k0), vals.get(k1)) {
                        ss[ch.node_idx] = lerp3(a, b, t);
                    }
                }
                AnimProperty::MorphWeights(vals, target_count) => {
                    let tc = (*target_count).max(1);
                    let mut out_w = vec![0.0f32; tc];
                    if ch.interp == AnimInterpolation3D::CubicSpline
                        && vals.len() >= (k1 + 1) * 3 * tc
                    {
                        for ti in 0..tc {
                            let v0 = vals[(k0 * 3 + 1) * tc + ti];
                            let b0 = vals[(k0 * 3 + 2) * tc + ti];
                            let v1 = vals[(k1 * 3 + 1) * tc + ti];
                            let a1 = vals[(k1 * 3) * tc + ti];
                            out_w[ti] = cubic_spline1(v0, b0, v1, a1, t, dt_seg);
                        }
                    } else if vals.len() >= (k1 + 1) * tc {
                        for ti in 0..tc {
                            let a = vals[k0 * tc + ti];
                            let b = vals[k1 * tc + ti];
                            out_w[ti] = a + (b - a) * t;
                        }
                    }
                    morph_map.insert(ch.node_idx, out_w);
                }
            }
        }
    }

    let mut world = vec![MAT4_ID; n];
    let mut done = vec![false; n];
    fn resolve(
        i: usize,
        model: &LoadedModel3D,
        ts: &[[f32; 3]],
        rs: &[[f32; 4]],
        ss: &[[f32; 3]],
        world: &mut [[[f32; 4]; 4]],
        done: &mut [bool],
        depth: usize,
    ) {
        if done[i] || depth > 128 {
            return;
        }
        let local = trs_to_mat4(ts[i], rs[i], ss[i]);
        if let Some(p) = model.nodes[i].parent {
            if p < model.nodes.len() && p != i {
                resolve(p, model, ts, rs, ss, world, done, depth + 1);
                world[i] = mat4_mul(world[p], local);
            } else {
                world[i] = local;
            }
        } else {
            world[i] = local;
        }
        done[i] = true;
    }
    for i in 0..n {
        resolve(i, model, &ts, &rs, &ss, &mut world, &mut done, 0);
    }
    (world, morph_map)
}

#[inline]
fn cubic_spline1(v0: f32, b0: f32, v1: f32, a1: f32, t: f32, dt: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    (2.0 * t3 - 3.0 * t2 + 1.0) * v0
        + (t3 - 2.0 * t2 + t) * dt * b0
        + (-2.0 * t3 + 3.0 * t2) * v1
        + (t3 - t2) * dt * a1
}

#[inline]
fn cubic_spline3(v0: [f32; 3], b0: [f32; 3], v1: [f32; 3], a1: [f32; 3], t: f32, dt: f32) -> [f32; 3] {
    [
        cubic_spline1(v0[0], b0[0], v1[0], a1[0], t, dt),
        cubic_spline1(v0[1], b0[1], v1[1], a1[1], t, dt),
        cubic_spline1(v0[2], b0[2], v1[2], a1[2], t, dt),
    ]
}

#[inline]
fn cubic_spline4(v0: [f32; 4], b0: [f32; 4], v1: [f32; 4], a1: [f32; 4], t: f32, dt: f32) -> [f32; 4] {
    [
        cubic_spline1(v0[0], b0[0], v1[0], a1[0], t, dt),
        cubic_spline1(v0[1], b0[1], v1[1], a1[1], t, dt),
        cubic_spline1(v0[2], b0[2], v1[2], a1[2], t, dt),
        cubic_spline1(v0[3], b0[3], v1[3], a1[3], t, dt),
    ]
}

/// Transform a normal vector by the cofactor (inverse-transpose) of the upper 3x3 of `m`.
#[inline]
fn mat4_mul_normal(m: &[[f32; 4]; 4], n: [f32; 3]) -> [f32; 3] {
    let c0 = [m[0][0], m[0][1], m[0][2]];
    let c1 = [m[1][0], m[1][1], m[1][2]];
    let c2 = [m[2][0], m[2][1], m[2][2]];
    let cof0 = cross3(c1, c2);
    let cof1 = cross3(c2, c0);
    let cof2 = cross3(c0, c1);
    normalize3([
        cof0[0] * n[0] + cof1[0] * n[1] + cof2[0] * n[2],
        cof0[1] * n[0] + cof1[1] * n[1] + cof2[1] * n[2],
        cof0[2] * n[0] + cof1[2] * n[1] + cof2[2] * n[2],
    ])
}

#[inline]
fn mat4_det3(m: &[[f32; 4]; 4]) -> f32 {
    let c0 = [m[0][0], m[0][1], m[0][2]];
    let c1 = [m[1][0], m[1][1], m[1][2]];
    let c2 = [m[2][0], m[2][1], m[2][2]];
    dot3(c0, cross3(c1, c2))
}

#[allow(clippy::too_many_arguments)]
fn compute_mesh_geometry(
    mesh: &SubMesh,
    model: &LoadedModel3D,
    world_mats: &[[[f32; 4]; 4]],
    anim_morphs: &std::collections::HashMap<usize, Vec<f32>>,
    active_anim: Option<usize>,
    time: f32,
    use_auto_smooth: bool,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 3]>, bool) {
    let base_corner = if use_auto_smooth && !mesh.corner_normals.is_empty() {
        &mesh.corner_normals
    } else if !mesh.has_authored_normals && !mesh.corner_normals.is_empty() {
        &mesh.corner_normals
    } else {
        &[][..]
    };

    // 1. Vertex morph frames (MD2)
    if !mesh.morph_frames.is_empty() {
        if let Some(clip) = active_anim.and_then(|i| model.animations.get(i)) {
            if let Some((start, end, fps)) = clip.morph_range {
                let span = (end.saturating_sub(start) + 1).max(1);
                let f_pos = time * fps;
                let f0 = start + (f_pos.floor() as usize % span);
                let f1 = start + ((f_pos.floor() as usize + 1) % span);
                let frac = f_pos.fract();
                if let (Some(a), Some(b)) = (mesh.morph_frames.get(f0), mesh.morph_frames.get(f1)) {
                    if a.len() == b.len() {
                        let pos = a
                            .iter()
                            .zip(b.iter())
                            .map(|(&p0, &p1)| lerp3(p0, p1, frac))
                            .collect();
                        return (pos, mesh.normals.clone(), base_corner.to_vec(), false);
                    }
                }
            }
        }
    }

    // Apply glTF morph targets if present
    let mut morphed_pos: Option<Vec<[f32; 3]>> = None;
    if !mesh.morph_targets.is_empty() {
        let weights: &[f32] = mesh
            .node_idx
            .and_then(|ni| anim_morphs.get(&ni).map(|v| v.as_slice()))
            .unwrap_or(&mesh.morph_weights);
        if weights.iter().any(|&w| w.abs() > 1e-4) {
            let mut mp = mesh.positions.clone();
            for (ti, target) in mesh.morph_targets.iter().enumerate() {
                let w = weights.get(ti).copied().unwrap_or(0.0);
                if w.abs() > 1e-4 {
                    for (dst, d) in mp.iter_mut().zip(target.iter()) {
                        dst[0] += d[0] * w;
                        dst[1] += d[1] * w;
                        dst[2] += d[2] * w;
                    }
                }
            }
            morphed_pos = Some(mp);
        }
    }
    let src_pos: &[[f32; 3]] = morphed_pos.as_deref().unwrap_or(&mesh.positions);

    // 2. Linear-Blend Skinning (glTF / GLB)
    if let Some(skin_idx) = mesh.skin_idx {
        if let Some(skin) = model.skins.get(skin_idx) {
            if !mesh.skin_joints.is_empty() && !mesh.skin_weights.is_empty() && !world_mats.is_empty() {
                let joint_mats: Vec<[[f32; 4]; 4]> = skin
                    .joints
                    .iter()
                    .enumerate()
                    .map(|(ji, &node_i)| {
                        let wm = world_mats.get(node_i).copied().unwrap_or(MAT4_ID);
                        let ibm = skin.inverse_bind_matrices.get(ji).copied().unwrap_or(MAT4_ID);
                        mat4_mul(wm, ibm)
                    })
                    .collect();

                let mut out_p = Vec::with_capacity(src_pos.len());
                let mut out_n = Vec::with_capacity(src_pos.len());
                for (vi, &p) in src_pos.iter().enumerate() {
                    let js = mesh.skin_joints.get(vi).copied().unwrap_or([0; 4]);
                    let ws = mesh.skin_weights.get(vi).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
                    let vn = mesh.normals.get(vi).copied().unwrap_or([0.0, 1.0, 0.0]);
                    let mut acc_p = [0.0f32; 3];
                    let mut acc_n = [0.0f32; 3];
                    let mut wsum = 0.0f32;
                    for k in 0..4 {
                        let wt = ws[k];
                        if wt > 1e-4 {
                            if let Some(jm) = joint_mats.get(js[k] as usize) {
                                let tp = mat4_mul_point(jm, p);
                                let tn = mat4_mul_normal(jm, vn);
                                acc_p[0] += tp[0] * wt;
                                acc_p[1] += tp[1] * wt;
                                acc_p[2] += tp[2] * wt;
                                acc_n[0] += tn[0] * wt;
                                acc_n[1] += tn[1] * wt;
                                acc_n[2] += tn[2] * wt;
                                wsum += wt;
                            }
                        }
                    }
                    if wsum > 1e-4 {
                        out_p.push([acc_p[0] / wsum, acc_p[1] / wsum, acc_p[2] / wsum]);
                        out_n.push(normalize3(acc_n));
                    } else {
                        out_p.push(p);
                        out_n.push(vn);
                    }
                }
                return (out_p, out_n, Vec::new(), false);
            }
        }
    }

    // 3. Rigid node transform (properly transforms normals + tracks negative scale!)
    if let Some(ni) = mesh.node_idx {
        if let Some(wm) = world_mats.get(ni) {
            let det = mat4_det3(wm);
            let neg_scale = det < 0.0;
            let pos = src_pos.iter().map(|&p| mat4_mul_point(wm, p)).collect();
            let nrm = mesh
                .normals
                .iter()
                .map(|&n| {
                    let tn = mat4_mul_normal(wm, n);
                    if neg_scale { scale3(tn, -1.0) } else { tn }
                })
                .collect();
            let cnrm = base_corner
                .iter()
                .map(|&n| {
                    let tn = mat4_mul_normal(wm, n);
                    if neg_scale { scale3(tn, -1.0) } else { tn }
                })
                .collect();
            return (pos, nrm, cnrm, neg_scale);
        }
    }

    (src_pos.to_vec(), mesh.normals.clone(), base_corner.to_vec(), false)
}

fn find_keyframe(times: &[f32], t: f32) -> (usize, usize, f32, f32) {
    if times.len() <= 1 || t <= times[0] {
        return (0, 0, 0.0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0, 0.0);
    }
    let idx = match times
        .binary_search_by(|v| v.partial_cmp(&t).unwrap_or(std::cmp::Ordering::Less))
    {
        Ok(i) => return (i, i, 0.0, 0.0),
        Err(i) => i.saturating_sub(1),
    };
    let next = (idx + 1).min(last);
    let dt = (times[next] - times[idx]).max(1e-6);
    (idx, next, ((t - times[idx]) / dt).clamp(0.0, 1.0), dt)
}

// ============================================================================
// Upgraded Interactive 3D ViewCube + Crisp Rotate CCW / CW + Ortho/Persp
// ============================================================================

fn render_viewcube_widget(ui: &mut Ui, panel_rect: Rect, opts: &mut Model3DViewOptions, p: &Palette) {
    let painter = ui.painter();
    let cube_center = Pos2::new(panel_rect.center().x, panel_rect.top() + 50.0);
    let cube_scale = 24.0f32;

    let verts: [[f32; 3]; 8] = [
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        [-1.0, 1.0, 1.0],
    ];

    let faces: [([usize; 4], [f32; 3], &str, f32, f32); 6] = [
        ([4, 5, 6, 7], [0.0, 0.0, 1.0], "FRONT", 0.0, 0.0),
        ([1, 0, 3, 2], [0.0, 0.0, -1.0], "BACK", std::f32::consts::PI, 0.0),
        ([5, 1, 2, 6], [1.0, 0.0, 0.0], "RIGHT", std::f32::consts::FRAC_PI_2, 0.0),
        ([0, 4, 7, 3], [-1.0, 0.0, 0.0], "LEFT", -std::f32::consts::FRAC_PI_2, 0.0),
        ([7, 6, 2, 3], [0.0, 1.0, 0.0], "TOP", 0.0, 1.53),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0], "BOTTOM", 0.0, -1.53),
    ];

    let cam = CameraBasis::from_opts(opts, 100.0, 100.0);
    // Subtle perspective projection for crisp, non-flat 3D cube depth
    let proj_v = |v: [f32; 3]| -> (Pos2, f32) {
        let rx = dot3(v, cam.right);
        let ry = dot3(v, cam.up);
        let rz = dot3(v, cam.forward);
        let persp = 4.6 / (4.6 + rz);
        (
            Pos2::new(
                cube_center.x + rx * cube_scale * persp,
                cube_center.y - ry * cube_scale * persp,
            ),
            rz,
        )
    };

    // Sleek translucent backing disc with subtle outer ring
    painter.circle_filled(cube_center, 46.0, p.bg_surface.gamma_multiply(0.86));
    painter.circle_stroke(cube_center, 46.0, Stroke::new(1.1, p.border_strong));
    painter.circle_stroke(cube_center, 42.5, Stroke::new(0.6, p.border_subtle));

    let cube_interact_rect = Rect::from_center_size(cube_center, Vec2::splat(92.0));
    let cube_resp = ui.interact(
        cube_interact_rect,
        ui.id().with("ufo_viewcube"),
        Sense::click(),
    );
    let hover_pos = cube_resp.hover_pos();

    // Sort visible faces back-to-front by camera-facing dot
    let mut visible: Vec<(f32, usize, [Pos2; 4])> = Vec::new();
    for (fi, (idxs, nrm, _, _, _)) in faces.iter().enumerate() {
        let facing = dot3(*nrm, scale3(cam.forward, -1.0));
        if facing > 0.03 {
            let pts = [
                proj_v(verts[idxs[0]]).0,
                proj_v(verts[idxs[1]]).0,
                proj_v(verts[idxs[2]]).0,
                proj_v(verts[idxs[3]]).0,
            ];
            visible.push((facing, fi, pts));
        }
    }
    visible.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut hovered_face: Option<usize> = None;
    for (_, fi, pts) in &visible {
        if let Some(hp) = hover_pos {
            if point_in_quad(hp, pts) {
                hovered_face = Some(*fi);
            }
        }
    }

    let light_dir = normalize3([0.45, 0.85, 0.55]);
    for (facing, fi, pts) in &visible {
        let is_hov = hovered_face == Some(*fi);
        // Directional 3D face shading so adjacent cube faces are clearly distinct
        let shade = (0.62 + 0.38 * (dot3(faces[*fi].1, light_dir) * 0.5 + 0.5)).clamp(0.55, 1.0);
        let fill = if is_hov {
            p.accent
        } else {
            let base = p.bg_surface_alt;
            Color32::from_rgb(
                (base.r() as f32 * shade).min(255.0) as u8,
                (base.g() as f32 * shade).min(255.0) as u8,
                (base.b() as f32 * shade).min(255.0) as u8,
            )
        };
        let txt_col = if is_hov { p.on_accent } else { p.text_primary };
        painter.add(egui::Shape::convex_polygon(
            pts.to_vec(),
            fill,
            Stroke::new(1.15, if is_hov { p.accent } else { p.border_strong }),
        ));
        if *facing > 0.22 {
            let fc = Pos2::new(
                (pts[0].x + pts[1].x + pts[2].x + pts[3].x) * 0.25,
                (pts[0].y + pts[1].y + pts[2].y + pts[3].y) * 0.25,
            );
            painter.text(
                fc,
                egui::Align2::CENTER_CENTER,
                faces[*fi].2,
                FontId::monospace(8.0),
                txt_col,
            );
        }
    }

    // Crisp RGB X/Y/Z axis triad emanating from cube origin corner (-1,-1,-1)
    let origin = proj_v([-1.18, -1.18, -1.18]).0;
    let axes = [
        ([-0.35, -1.18, -1.18], Color32::from_rgb(0xEF, 0x44, 0x44), "X"),
        ([-1.18, -0.35, -1.18], Color32::from_rgb(0x22, 0xC5, 0x5E), "Y"),
        ([-1.18, -1.18, -0.35], Color32::from_rgb(0x3B, 0x82, 0xF6), "Z"),
    ];
    for (tip, col, lbl) in axes {
        let tp = proj_v(tip).0;
        painter.line_segment([origin, tp], Stroke::new(1.5, col));
        painter.text(
            tp,
            egui::Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(7.5),
            col,
        );
    }

    if let Some(fi) = hovered_face {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        track_tooltip(&cube_resp, &format!("ORTHOGRAPHIC {} VIEW", faces[fi].2));
        if cube_resp.clicked() {
            opts.snap_to_ortho(faces[fi].3, faces[fi].4);
            ui.ctx().request_repaint();
        }
    }

    // Row of Rotate CCW (-90°), Rotate CW (+90°), and Ortho/Persp toggle below ViewCube
    let row_y = cube_center.y + 54.0;
    let btn_w = 36.0;
    let btn_h = 26.0;
    let gap = 6.0;

    // 1. Rotate Counter-Clockwise (Anticlockwise) — uses FontId::proportional so Phosphor icon renders!
    let ccw_rect = Rect::from_min_size(
        Pos2::new(cube_center.x - btn_w - gap * 0.5, row_y),
        Vec2::new(btn_w, btn_h),
    );
    let ccw_resp = ui
        .interact(ccw_rect, ui.id().with("ufo_3d_ccw"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    paint_mini_btn(
        painter,
        ccw_rect,
        egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE,
        true,
        false,
        ccw_resp.hovered(),
        p,
    );
    track_tooltip(&ccw_resp, "ROTATE VIEW ANTICLOCKWISE 90°");
    if ccw_resp.clicked() {
        opts.rotate_roll_90(false);
        ui.ctx().request_repaint();
    }

    // 2. Rotate Clockwise — uses FontId::proportional so Phosphor icon renders!
    let cw_rect = Rect::from_min_size(
        Pos2::new(cube_center.x + gap * 0.5, row_y),
        Vec2::new(btn_w, btn_h),
    );
    let cw_resp = ui
        .interact(cw_rect, ui.id().with("ufo_3d_cw"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    paint_mini_btn(
        painter,
        cw_rect,
        egui_phosphor::regular::ARROW_CLOCKWISE,
        true,
        false,
        cw_resp.hovered(),
        p,
    );
    track_tooltip(&cw_resp, "ROTATE VIEW CLOCKWISE 90°");
    if cw_resp.clicked() {
        opts.rotate_roll_90(true);
        ui.ctx().request_repaint();
    }

    // 3. ORTHO / PERSP pill button
    let proj_rect = Rect::from_min_size(
        Pos2::new(cube_center.x - 39.0, row_y + btn_h + 6.0),
        Vec2::new(78.0, 22.0),
    );
    let proj_resp = ui
        .interact(proj_rect, ui.id().with("ufo_3d_proj"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    paint_mini_btn(
        painter,
        proj_rect,
        if opts.orthographic { "ORTHO" } else { "PERSP" },
        false,
        opts.orthographic,
        proj_resp.hovered(),
        p,
    );
    track_tooltip(&proj_resp, "TOGGLE ORTHOGRAPHIC / PERSPECTIVE");
    if proj_resp.clicked() {
        opts.orthographic = !opts.orthographic;
        opts.dirty = true;
        ui.ctx().request_repaint();
    }
}

fn paint_mini_btn(
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    is_icon: bool,
    active: bool,
    hovered: bool,
    p: &Palette,
) {
    let fill = if active || hovered {
        p.accent
    } else {
        p.bg_surface.gamma_multiply(0.92)
    };
    let fg = if active || hovered {
        p.on_accent
    } else {
        p.text_primary
    };
    let stroke = if active || hovered {
        p.accent
    } else {
        p.border_strong
    };
    painter.rect(
        rect,
        CornerRadius::same(11),
        fill,
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    let font = if is_icon {
        FontId::proportional(15.0)
    } else {
        FontId::monospace(10.0)
    };
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        fg,
    );
}

fn point_in_quad(pt: Pos2, q: &[Pos2; 4]) -> bool {
    let mut pos = 0;
    let mut neg = 0;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.x - a.x) * (pt.y - a.y) - (b.y - a.y) * (pt.x - a.x);
        if cross > 0.0 {
            pos += 1;
        } else if cross < 0.0 {
            neg += 1;
        }
    }
    pos == 0 || neg == 0
}

// ============================================================================
// Low-Level X-Ray, Line & Point Rasterization Primitives
// ============================================================================

#[inline]
fn edge_fn(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (c.0 - a.0) * (b.1 - a.1) - (c.1 - a.1) * (b.0 - a.0)
}

#[allow(clippy::too_many_arguments)]
fn rasterize_tri_xray(
    fb: &mut [u8],
    w: u32,
    h: u32,
    p0: (f32, f32, f32),
    p1: (f32, f32, f32),
    p2: (f32, f32, f32),
    col: [u8; 3],
    alpha: f32,
) {
    let area = edge_fn((p0.0, p0.1), (p1.0, p1.1), (p2.0, p2.1));
    if area.abs() < 0.25 {
        return;
    }
    let inv_area = 1.0 / area;
    let x0 = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as i32;
    let x1 = p0.0.max(p1.0).max(p2.0).ceil().min((w - 1) as f32) as i32;
    let y0 = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as i32;
    let y1 = p0.1.max(p1.1).max(p2.1).ceil().min((h - 1) as f32) as i32;

    let ar = col[0] as f32 * alpha;
    let ag = col[1] as f32 * alpha;
    let ab = col[2] as f32 * alpha;

    for y in y0..=y1 {
        let py = y as f32 + 0.5;
        let row = (y as usize) * (w as usize);
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let w0 = edge_fn((p1.0, p1.1), (p2.0, p2.1), (px, py)) * inv_area;
            let w1 = edge_fn((p2.0, p2.1), (p0.0, p0.1), (px, py)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let o = (row + x as usize) * 4;
                fb[o] = (fb[o] as f32 + ar).min(255.0) as u8;
                fb[o + 1] = (fb[o + 1] as f32 + ag).min(255.0) as u8;
                fb[o + 2] = (fb[o + 2] as f32 + ab).min(255.0) as u8;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_line_blend(
    fb: &mut [u8],
    zbuf: &mut [f32],
    w: u32,
    h: u32,
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    col: [u8; 3],
    alpha: f32,
    use_z: bool,
) {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let steps = dx.abs().max(dy.abs()).ceil().min(2000.0) as i32;
    if steps <= 0 {
        return;
    }
    let inv = 1.0 / steps as f32;
    let wi = w as i32;
    let hi = h as i32;
    let inv_a = 1.0 - alpha;

    for s in 0..=steps {
        let t = s as f32 * inv;
        let x = (a.0 + dx * t) as i32;
        let y = (a.1 + dy * t) as i32;
        if x < 0 || x >= wi || y < 0 || y >= hi {
            continue;
        }
        let idx = (y as usize) * (w as usize) + x as usize;
        let z = a.2 + (b.2 - a.2) * t;
        if use_z && z > zbuf[idx] + 0.004 {
            continue;
        }
        if use_z {
            zbuf[idx] = z;
        }
        let o = idx * 4;
        fb[o] = (fb[o] as f32 * inv_a + col[0] as f32 * alpha) as u8;
        fb[o + 1] = (fb[o + 1] as f32 * inv_a + col[1] as f32 * alpha) as u8;
        fb[o + 2] = (fb[o + 2] as f32 * inv_a + col[2] as f32 * alpha) as u8;
    }
}

fn draw_thick_line(
    fb: &mut [u8],
    w: u32,
    h: u32,
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    col: [u8; 3],
) {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let steps = dx.abs().max(dy.abs()).ceil().min(1400.0) as i32;
    if steps <= 0 {
        return;
    }
    let inv = 1.0 / steps as f32;
    let wi = w as i32;
    let hi = h as i32;
    for s in 0..=steps {
        let t = s as f32 * inv;
        let cx = (a.0 + dx * t) as i32;
        let cy = (a.1 + dy * t) as i32;
        for oy in -1..=1 {
            for ox in -1..=1 {
                let x = cx + ox;
                let y = cy + oy;
                if x >= 0 && x < wi && y >= 0 && y < hi {
                    let o = ((y as usize) * (w as usize) + x as usize) * 4;
                    fb[o] = col[0];
                    fb[o + 1] = col[1];
                    fb[o + 2] = col[2];
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn plot_point(
    fb: &mut [u8],
    zbuf: &mut [f32],
    w: u32,
    h: u32,
    cx: i32,
    cy: i32,
    z: f32,
    col: [u8; 3],
    rad: i32,
) {
    let wi = w as i32;
    let hi = h as i32;
    for oy in -rad..=rad {
        for ox in -rad..=rad {
            let x = cx + ox;
            let y = cy + oy;
            if x >= 0 && x < wi && y >= 0 && y < hi {
                let idx = (y as usize) * (w as usize) + x as usize;
                if z < zbuf[idx] {
                    zbuf[idx] = z;
                    let o = idx * 4;
                    fb[o] = col[0];
                    fb[o + 1] = col[1];
                    fb[o + 2] = col[2];
                }
            }
        }
    }
}

fn plot_circle(fb: &mut [u8], w: u32, h: u32, cx: i32, cy: i32, rad: i32, col: [u8; 3]) {
    let wi = w as i32;
    let hi = h as i32;
    let r2 = rad * rad;
    for oy in -rad..=rad {
        for ox in -rad..=rad {
            if ox * ox + oy * oy <= r2 {
                let x = cx + ox;
                let y = cy + oy;
                if x >= 0 && x < wi && y >= 0 && y < hi {
                    let o = ((y as usize) * (w as usize) + x as usize) * 4;
                    fb[o] = col[0];
                    fb[o + 1] = col[1];
                    fb[o + 2] = col[2];
                }
            }
        }
    }
}

// ============================================================================
// Vector Math Helpers
// ============================================================================

#[inline]
fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn scale3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn normalize3(a: [f32; 3]) -> [f32; 3] {
    let l = dot3(a, a).sqrt();
    if l > 1e-6 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn tri_normal(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) -> [f32; 3] {
    normalize3(cross3(sub3(p1, p0), sub3(p2, p0)))
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn nlerp_quat(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    normalize_quat([
        a[0] + (b[0] * sign - a[0]) * t,
        a[1] + (b[1] * sign - a[1]) * t,
        a[2] + (b[2] * sign - a[2]) * t,
        a[3] + (b[3] * sign - a[3]) * t,
    ])
}

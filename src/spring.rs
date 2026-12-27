use eframe::egui::{
    self, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, Vec2,
};

/// Fast, snappy Apple-style damped spring (inspired by iOS/macOS spring physics, tuned for high-FPS desktop).
#[derive(Debug, Clone, Copy)]
pub struct SpringF32 {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringF32 {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    /// Snappy high-refresh desktop spring (~110ms settle, critically damped, zero sluggishness).
    pub fn snappy(initial: f32) -> Self {
        Self::new(initial, 780.0, 54.0)
    }

    /// Slightly lively spring for UI overlays (like Chrome/macOS top-edge HUD).
    pub fn lively(initial: f32) -> Self {
        Self::new(initial, 640.0, 42.0)
    }

    pub fn snap(&mut self, v: f32) {
        self.value = v;
        self.target = v;
        self.velocity = 0.0;
    }

    /// Advance spring using sub-stepped semi-implicit Euler so it stays stable at any refresh rate (60–240Hz+).
    /// Returns `true` if still animating (caller should request repaint).
    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0005, 0.033);
        let substeps = 4;
        let h = dt / substeps as f32;

        for _ in 0..substeps {
            let disp = self.value - self.target;
            let accel = -self.stiffness * disp - self.damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }

        if (self.value - self.target).abs() < 0.002 && self.velocity.abs() < 0.01 {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SpringVec2 {
    pub x: SpringF32,
    pub y: SpringF32,
}

impl SpringVec2 {
    pub fn new(initial: Vec2, stiffness: f32, damping: f32) -> Self {
        Self {
            x: SpringF32::new(initial.x, stiffness, damping),
            y: SpringF32::new(initial.y, stiffness, damping),
        }
    }

    pub fn snappy(initial: Vec2) -> Self {
        Self::new(initial, 780.0, 54.0)
    }

    pub fn value(&self) -> Vec2 {
        Vec2::new(self.x.value, self.y.value)
    }

    pub fn target(&self) -> Vec2 {
        Vec2::new(self.x.target, self.y.target)
    }

    pub fn set_target(&mut self, t: Vec2) {
        self.x.target = t.x;
        self.y.target = t.y;
    }

    pub fn snap(&mut self, v: Vec2) {
        self.x.snap(v.x);
        self.y.snap(v.y);
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mx = self.x.step(dt);
        let my = self.y.step(dt);
        mx || my
    }
}

/// Global spring-tracked floating tooltip that smoothly follows the mouse cursor.
#[derive(Debug, Clone)]
pub struct CursorTooltipState {
    pub text: Option<String>,
    pub pos: SpringVec2,
    pub alpha: SpringF32,
    pub initialized: bool,
}

impl Default for CursorTooltipState {
    fn default() -> Self {
        Self {
            text: None,
            pos: SpringVec2::new(Vec2::ZERO, 820.0, 52.0),
            alpha: SpringF32::new(0.0, 720.0, 48.0),
            initialized: false,
        }
    }
}

const TOOLTIP_ID_KEY: &str = "ufo_cursor_tooltip_text";

/// Clear the hovered tooltip text at the start of each frame.
pub fn begin_tooltip_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp::<Option<String>>(egui::Id::new(TOOLTIP_ID_KEY), None);
    });
}

/// Register a sleek cursor-following tooltip when a widget response is hovered.
pub fn track_tooltip(resp: &egui::Response, text: &str) {
    if resp.hovered() {
        resp.ctx.data_mut(|d| {
            d.insert_temp::<Option<String>>(
                egui::Id::new(TOOLTIP_ID_KEY),
                Some(text.to_string()),
            );
        });
    }
}

/// Render the smooth spring-following tooltip near the mouse pointer.
pub fn render_cursor_tooltip(
    ctx: &egui::Context,
    state: &mut CursorTooltipState,
    bg: Color32,
    fg: Color32,
    accent: Color32,
) {
    let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.033);
    let active_text: Option<String> = ctx
        .data(|d| d.get_temp::<Option<String>>(egui::Id::new(TOOLTIP_ID_KEY)))
        .flatten();

    if let Some(txt) = active_text {
        state.text = Some(txt);
        state.alpha.target = 1.0;
    } else {
        state.alpha.target = 0.0;
    }

    let screen = ctx.screen_rect();
    if let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) {
        let desired = Vec2::new(pointer.x + 15.0, pointer.y + 18.0);
        if !state.initialized {
            state.pos.snap(desired);
            state.initialized = true;
        } else {
            state.pos.set_target(desired);
        }
    }

    let mut moving = state.alpha.step(dt);
    if state.alpha.value > 0.01 {
        moving |= state.pos.step(dt);
    }
    if moving {
        ctx.request_repaint();
    }

    if state.alpha.value <= 0.02 {
        if state.alpha.target == 0.0 {
            state.text = None;
        }
        return;
    }

    let Some(ref label) = state.text else {
        return;
    };

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("ufo_spring_cursor_tooltip"),
    ));
    let font = FontId::monospace(10.5);
    let galley = painter.layout_no_wrap(label.clone(), font, fg);
    let pad = Vec2::new(10.0, 5.0);
    let box_sz = galley.size() + pad * 2.0;

    let mut p = state.pos.value();
    if p.x + box_sz.x > screen.right() - 8.0 {
        p.x = (p.x - box_sz.x - 24.0).max(screen.left() + 8.0);
    }
    if p.y + box_sz.y > screen.bottom() - 8.0 {
        p.y = (p.y - box_sz.y - 26.0).max(screen.top() + 8.0);
    }

    let rect = Rect::from_min_size(Pos2::new(p.x, p.y), box_sz);
    let a = state.alpha.value.clamp(0.0, 1.0);
    let bg_a = Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), (a * 238.0) as u8);
    let border_a =
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), (a * 220.0) as u8);
    let fg_a = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), (a * 255.0) as u8);

    // Soft drop shadow
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 2.0)),
        CornerRadius::same(7),
        Color32::from_black_alpha((a * 95.0) as u8),
    );
    painter.rect_filled(rect, CornerRadius::same(7), bg_a);
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, border_a),
        StrokeKind::Inside,
    );

    let galley_tinted = painter.layout_no_wrap(label.clone(), FontId::monospace(10.5), fg_a);
    painter.galley(rect.min + pad, galley_tinted, fg_a);
}

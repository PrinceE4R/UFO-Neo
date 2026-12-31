use base64::Engine;
use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, TextureHandle, Ui, Vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::theme::Palette;

pub enum CachedImage {
    Loaded {
        texture: TextureHandle,
        size: [usize; 2],
    },
    Failed(String),
}

/// Caches decoded local and inline base64 images as GPU textures with a WordCraft-style
/// bounded LRU memory budget (128 MB / 128 textures) so huge docs never leak VRAM.
const MAX_IMAGE_CACHE_BYTES: usize = 128 * 1024 * 1024;
const MAX_IMAGE_CACHE_ENTRIES: usize = 128;

#[derive(Default)]
pub struct ImageCache {
    entries: HashMap<String, CachedImage>,
    last_used: HashMap<String, u64>,
    entry_bytes: HashMap<String, usize>,
    total_bytes: usize,
    tick: u64,
}

impl ImageCache {
    fn touch(&mut self, key: &str) {
        self.tick = self.tick.wrapping_add(1);
        self.last_used.insert(key.to_string(), self.tick);
    }

    fn insert_bounded(&mut self, key: String, item: CachedImage) {
        let est_bytes = match &item {
            CachedImage::Loaded { size, .. } => size[0].saturating_mul(size[1]).saturating_mul(4),
            CachedImage::Failed(_) => 256,
        };
        if let Some(prev_b) = self.entry_bytes.insert(key.clone(), est_bytes) {
            self.total_bytes = self.total_bytes.saturating_sub(prev_b);
        }
        self.total_bytes = self.total_bytes.saturating_add(est_bytes);
        self.entries.insert(key.clone(), item);
        self.touch(&key);

        while (self.total_bytes > MAX_IMAGE_CACHE_BYTES || self.entries.len() > MAX_IMAGE_CACHE_ENTRIES)
            && self.entries.len() > 1
        {
            let victim = self
                .last_used
                .iter()
                .filter(|(k, _)| k.as_str() != key.as_str())
                .min_by_key(|(_, &t)| t)
                .map(|(k, _)| k.clone());
            let Some(vkey) = victim else { break };
            self.entries.remove(&vkey);
            self.last_used.remove(&vkey);
            if let Some(b) = self.entry_bytes.remove(&vkey) {
                self.total_bytes = self.total_bytes.saturating_sub(b);
            }
        }
    }

    pub fn get_or_load(
        &mut self,
        ctx: &egui::Context,
        base_dir: &Path,
        src: &str,
    ) -> &CachedImage {
        let key = format!("{}::{}", base_dir.display(), src);
        if !self.entries.contains_key(&key) {
            let loaded = load_image_entry(ctx, base_dir, src, &key);
            self.insert_bounded(key.clone(), loaded);
        } else {
            self.touch(&key);
        }
        self.entries.get(&key).unwrap()
    }

    pub fn load_base64_blob(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        b64_data: &str,
    ) -> &CachedImage {
        if !self.entries.contains_key(key) {
            let cleaned: String = b64_data.chars().filter(|c| !c.is_whitespace()).collect();
            let entry = match base64::engine::general_purpose::STANDARD.decode(&cleaned) {
                Ok(bytes) => decode_bytes_to_texture(ctx, key, &bytes),
                Err(e) => CachedImage::Failed(format!("Invalid base64 image: {}", e)),
            };
            self.insert_bounded(key.to_string(), entry);
        } else {
            self.touch(key);
        }
        self.entries.get(key).unwrap()
    }
}

/// Compute display size for an embedded GitHub-style image honoring optional HTML `width`/`height` attributes.
pub fn compute_github_image_size(
    nat_w: f32,
    nat_h: f32,
    req_w: Option<f32>,
    req_h: Option<f32>,
    max_w: f32,
) -> Vec2 {
    let nw = nat_w.max(1.0);
    let nh = nat_h.max(1.0);
    let (mut w, mut h) = match (req_w, req_h) {
        (Some(rw), Some(rh)) => (rw.max(1.0), rh.max(1.0)),
        (Some(rw), None) => (rw.max(1.0), nh * (rw.max(1.0) / nw)),
        (None, Some(rh)) => (nw * (rh.max(1.0) / nh), rh.max(1.0)),
        (None, None) => (nw, nh),
    };
    let cap_w = max_w.max(40.0);
    if w > cap_w {
        let sc = cap_w / w;
        w *= sc;
        h *= sc;
    }
    if h > 640.0 && req_h.is_none() {
        let sc = 640.0 / h;
        w *= sc;
        h *= sc;
    }
    Vec2::new(w.max(8.0), h.max(8.0))
}

/// Measure a GitHub-style inline image (loading it into cache if needed) without drawing it yet.
pub fn measure_github_image(
    ctx: &egui::Context,
    cache: &mut ImageCache,
    base_dir: &Path,
    src: &str,
    req_w: Option<f32>,
    req_h: Option<f32>,
    max_w: f32,
) -> Option<Vec2> {
    match cache.get_or_load(ctx, base_dir, src) {
        CachedImage::Loaded { size, .. } => Some(compute_github_image_size(
            size[0] as f32,
            size[1] as f32,
            req_w,
            req_h,
            max_w,
        )),
        CachedImage::Failed(_) => None,
    }
}

/// Render a clean borderless GitHub-style image (honoring `width`/`height` and optional clickable `href`).
/// Returns `Some(PathBuf)` if the user clicked a local file link.
#[allow(clippy::too_many_arguments)]
pub fn render_github_image(
    ui: &mut Ui,
    cache: &mut ImageCache,
    base_dir: &Path,
    src: &str,
    alt: &str,
    req_w: Option<f32>,
    req_h: Option<f32>,
    href: Option<&str>,
    max_w: f32,
    p: &Palette,
) -> Option<PathBuf> {
    let ctx = ui.ctx().clone();
    let mut open_local = None;
    match cache.get_or_load(&ctx, base_dir, src) {
        CachedImage::Loaded { texture, size } => {
            let sz = compute_github_image_size(size[0] as f32, size[1] as f32, req_w, req_h, max_w);
            let mut img = egui::Image::new(texture).fit_to_exact_size(sz);
            if href.is_some() {
                img = img.sense(egui::Sense::click());
            }
            let mut resp = ui.add(img);
            if let Some(link) = href {
                resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let tip = if !alt.is_empty() {
                    format!("{} — {}", alt, link)
                } else {
                    link.to_string()
                };
                resp = resp.on_hover_text(tip);
                if resp.clicked() {
                    if link.starts_with("http://") || link.starts_with("https://") || link.starts_with("mailto:") {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(link));
                    } else if !link.starts_with('#') {
                        let resolved = resolve_local_path(base_dir, link);
                        if resolved.exists() {
                            open_local = Some(resolved);
                        }
                    }
                }
            } else if !alt.is_empty() {
                resp.on_hover_text(alt);
            }
        }
        CachedImage::Failed(err) => {
            let label = if !alt.is_empty() { alt } else { src };
            ui.label(
                egui::RichText::new(format!("[image: {}]", label))
                    .monospace()
                    .size(11.0)
                    .color(p.text_muted),
            )
            .on_hover_text(err);
        }
    }
    open_local
}

/// Render an image inside a document view, resolving relative paths against `base_dir`.
pub fn render_embedded_image(
    ui: &mut Ui,
    cache: &mut ImageCache,
    base_dir: &Path,
    src: &str,
    alt: &str,
    p: &Palette,
) {
    let ctx = ui.ctx().clone();
    let max_w = ui.available_width().min(780.0).max(120.0);

    match cache.get_or_load(&ctx, base_dir, src) {
        CachedImage::Loaded { texture, size } => {
            let nat_w = size[0].max(1) as f32;
            let nat_h = size[1].max(1) as f32;
            let scale = (max_w / nat_w).min(1.0);
            let display_size = Vec2::new(nat_w * scale, (nat_h * scale).min(520.0));
            let final_w = if nat_h * scale > 520.0 {
                nat_w * (520.0 / nat_h)
            } else {
                display_size.x
            };
            let final_size = Vec2::new(final_w, display_size.y);

            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0_f32, p.border_subtle))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.add(
                        egui::Image::new(texture)
                            .fit_to_exact_size(final_size)
                            .corner_radius(CornerRadius::same(4)),
                    );
                    if !alt.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(alt)
                                .size(11.5)
                                .color(p.text_muted)
                                .italics(),
                        );
                    }
                });
            ui.add_space(8.0);
        }
        CachedImage::Failed(reason) => {
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0_f32, p.border_strong))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("IMG")
                                .monospace()
                                .size(10.0)
                                .color(p.on_accent)
                                .background_color(p.accent),
                        );
                        let caption = if alt.is_empty() { src } else { alt };
                        ui.label(
                            egui::RichText::new(format!("{} — {}", caption, reason))
                                .size(11.5)
                                .color(p.text_muted)
                                .monospace(),
                        );
                    });
                });
            ui.add_space(6.0);
        }
    }
}

fn load_image_entry(ctx: &egui::Context, base_dir: &Path, src: &str, key: &str) -> CachedImage {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return CachedImage::Failed("Empty image source".into());
    }

    // 1. Inline data URI: data:image/png;base64,...
    if let Some(rest) = trimmed.strip_prefix("data:") {
        if let Some((meta, payload)) = rest.split_once(',') {
            if meta.to_ascii_lowercase().contains("base64") {
                let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
                return match base64::engine::general_purpose::STANDARD.decode(&cleaned) {
                    Ok(bytes) => decode_bytes_to_texture(ctx, key, &bytes),
                    Err(e) => CachedImage::Failed(format!("Base64 error: {}", e)),
                };
            }
        }
        return CachedImage::Failed("Unsupported data URI".into());
    }

    // 2. Remote HTTP(S) URLs (offline-safe notice)
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return CachedImage::Failed("Remote URL (offline viewer)".into());
    }

    // 3. Local relative or absolute path
    let resolved = resolve_local_path(base_dir, trimmed);
    match std::fs::read(&resolved) {
        Ok(bytes) => decode_bytes_to_texture(ctx, key, &bytes),
        Err(_) => CachedImage::Failed(format!("Not found: {}", resolved.display())),
    }
}

pub fn resolve_local_path(base_dir: &Path, raw: &str) -> PathBuf {
    let mut cleaned = raw
        .trim()
        .trim_start_matches("file:///")
        .trim_start_matches("file://")
        .split('?')
        .next()
        .unwrap_or(raw)
        .split('#')
        .next()
        .unwrap_or(raw)
        .replace("%20", " ");

    // Handle leading `/` on Windows paths like `/C:/foo`
    if cleaned.len() >= 3 && cleaned.starts_with('/') && cleaned.as_bytes()[2] == b':' {
        cleaned.remove(0);
    }

    let candidate = PathBuf::from(&cleaned);
    if candidate.is_absolute() {
        candidate
    } else {
        base_dir.join(candidate)
    }
}

fn decode_bytes_to_texture(ctx: &egui::Context, key: &str, bytes: &[u8]) -> CachedImage {
    match image::load_from_memory(bytes) {
        Ok(dyn_img) => {
            let rgba = dyn_img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            let texture = ctx.load_texture(key, color_img, egui::TextureOptions::LINEAR);
            CachedImage::Loaded { texture, size }
        }
        Err(e) => CachedImage::Failed(format!("Unsupported image format ({})", e)),
    }
}

#[allow(dead_code)]
fn _keep_color32(_: Color32) {}

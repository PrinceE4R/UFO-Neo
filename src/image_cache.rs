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

/// Caches decoded local and inline base64 images as GPU textures for Markdown, HTML, RST, AsciiDoc, Org, and FB2.
#[derive(Default)]
pub struct ImageCache {
    entries: HashMap<String, CachedImage>,
}

impl ImageCache {
    pub fn get_or_load(
        &mut self,
        ctx: &egui::Context,
        base_dir: &Path,
        src: &str,
    ) -> &CachedImage {
        let key = format!("{}::{}", base_dir.display(), src);
        if !self.entries.contains_key(&key) {
            let loaded = load_image_entry(ctx, base_dir, src, &key);
            self.entries.insert(key.clone(), loaded);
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
            self.entries.insert(key.to_string(), entry);
        }
        self.entries.get(key).unwrap()
    }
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

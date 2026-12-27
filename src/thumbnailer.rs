//! Headless OS Thumbnail Renderer for Windows Explorer (COM ShellEx) & Linux (.thumbnailer).
//!
//! Invoked via:
//!   `ufo-neo --thumbnail <input_path> <output_png_path> [size]`
//!   `ufo-neo --thumbnail-bgra <input_path> <output_bgra_path> [size]`
//!
//! Renders UFO - Neo's signature chamfered obsidian metadata preview card with acid-lime accent,
//! live content preview (3D/CAD isometric rasterizer, images/SVG/HDR/EXR/PSD, PDF page 1,
//! code/text lines, or format badge), and bottom filename telemetry label.

use crate::detector::{detect_format, FileFormat};
use crate::viewers::image_decode::decode_image_file;
use crate::viewers::model3d_decode::{
    decode_model3d_file, mat4_mul, mat4_mul_point, trs_to_mat4, LoadedModel3D, PrimitiveMode3D,
    MAT4_ID,
};
use crate::viewers::pdf_viewer::LoadedPdf;
use std::path::Path;

const MAX_READ_BYTES: u64 = 128 * 1024 * 1024; // 128 MB safety cap for fast Explorer thumbnailing

const BG_CARD: [u8; 4] = [0x0B, 0x0C, 0x0F, 0xFF];
const BG_VIEWPORT: [u8; 4] = [0x11, 0x13, 0x18, 0xFF];
const ACCENT: [u8; 4] = [0xC8, 0xFD, 0x04, 0xFF];
const BORDER_DIM: [u8; 4] = [0x26, 0x2A, 0x33, 0xFF];
const TEXT_LIGHT: [u8; 4] = [0xEC, 0xEE, 0xF4, 0xFF];
const TEXT_MUTED: [u8; 4] = [0x8A, 0x90, 0x9E, 0xFF];

/// Entrypoint for `--thumbnail` (PNG) and `--thumbnail-bgra` (raw `[u32 w, u32 h, BGRA...]`).
pub fn run_thumbnail_cli(
    input: &Path,
    output: &Path,
    size: u32,
    raw_bgra: bool,
) -> Result<(), String> {
    let dim = size.clamp(64, 512);
    let rgba = render_file_thumbnail_card(input, dim)?;

    if raw_bgra {
        let mut out = Vec::with_capacity(8 + (dim * dim * 4) as usize);
        out.extend_from_slice(&dim.to_le_bytes());
        out.extend_from_slice(&dim.to_le_bytes());
        // Premultiplied BGRA for Win32 CreateDIBSection / WTSAT_ARGB
        for px in rgba.chunks_exact(4) {
            let a = px[3] as u32;
            let b = ((px[2] as u32 * a + 127) / 255) as u8;
            let g = ((px[1] as u32 * a + 127) / 255) as u8;
            let r = ((px[0] as u32 * a + 127) / 255) as u8;
            out.push(b);
            out.push(g);
            out.push(r);
            out.push(px[3]);
        }
        std::fs::write(output, &out)
            .map_err(|e| format!("Failed to write BGRA thumbnail: {}", e))?;
    } else {
        let img = image::RgbaImage::from_raw(dim, dim, rgba)
            .ok_or_else(|| "Thumbnail RGBA buffer dimension mismatch".to_string())?;
        img.save_with_format(output, image::ImageFormat::Png)
            .map_err(|e| format!("Failed to save PNG thumbnail: {}", e))?;
    }
    Ok(())
}

/// Render a square `dim x dim` chamfered UFO - Neo preview card for `input`.
pub fn render_file_thumbnail_card(input: &Path, dim: u32) -> Result<Vec<u8>, String> {
    let w = dim as usize;
    let h = dim as usize;
    let mut fb = vec![0u8; w * h * 4]; // Transparent outside chamfered card

    let chamfer = (w / 10).max(10);
    let pad = (w / 24).max(6);
    let footer_h = (h / 6).max(24);

    // 1. Draw chamfered obsidian card (top-left & bottom-right 45-deg chamfers matching sidebar card)
    draw_chamfered_card(&mut fb, w, h, chamfer, BG_CARD, ACCENT, BORDER_DIM);

    // Inner preview viewport rect
    let vx0 = pad + 4;
    let vy0 = pad + 4;
    let vx1 = w.saturating_sub(pad + 4);
    let vy1 = h.saturating_sub(footer_h + 4);
    let vw = vx1.saturating_sub(vx0).max(16);
    let vh = vy1.saturating_sub(vy0).max(16);

    fill_rect_clipped(&mut fb, w, h, vx0, vy0, vw, vh, BG_VIEWPORT, chamfer);

    // Read file bytes safely (cap for massive videos/archives so Explorer never stalls)
    let file_len = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
    let bytes = if file_len > MAX_READ_BYTES {
        read_head_bytes(input, 65_536).unwrap_or_default()
    } else {
        std::fs::read(input).unwrap_or_default()
    };

    let format = detect_format(input, &bytes);
    let ext_upper = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| "FILE".to_string());

    // 2. Render format-specific preview into inner viewport
    let mut rendered_content = false;
    match format {
        FileFormat::Image { kind, .. } => {
            if let Ok(img) = decode_image_file(input, &bytes, kind) {
                if let Some(src) = img.current_rgba(0) {
                    blit_letterboxed(
                        &mut fb,
                        w,
                        h,
                        vx0,
                        vy0,
                        vw,
                        vh,
                        src,
                        img.width as usize,
                        img.height as usize,
                        chamfer,
                    );
                    rendered_content = true;
                }
            }
        }
        FileFormat::Model3D { kind, .. } => {
            if let Ok(model) = decode_model3d_file(input, &bytes, kind) {
                let mut m_fb = vec![0u8; vw * vh * 4];
                if rasterize_model3d_preview(&model, &mut m_fb, vw, vh) {
                    blit_rgba_clipped(&mut fb, w, h, vx0, vy0, &m_fb, vw, vh, chamfer);
                    rendered_content = true;
                }
            }
        }
        FileFormat::Pdf => {
            if let Ok(mut doc) = LoadedPdf::from_bytes(bytes.clone()) {
                doc.rasterize_page(0, 0.75);
                if doc.cached_width > 0 && doc.cached_height > 0 && !doc.raw_page_rgba.is_empty() {
                    blit_letterboxed(
                        &mut fb,
                        w,
                        h,
                        vx0,
                        vy0,
                        vw,
                        vh,
                        &doc.raw_page_rgba,
                        doc.cached_width as usize,
                        doc.cached_height as usize,
                        chamfer,
                    );
                    rendered_content = true;
                }
            }
        }
        FileFormat::Text { .. } => {
            if let Ok(text) = std::str::from_utf8(&bytes[..bytes.len().min(4096)]) {
                draw_code_preview(&mut fb, w, h, vx0, vy0, vw, vh, text, chamfer);
                rendered_content = true;
            }
        }
        _ => {}
    }

    if !rendered_content {
        let cat_label = match format {
            FileFormat::Audio { .. } => "AUDIO",
            FileFormat::Video { .. } => "VIDEO",
            FileFormat::Font { .. } => "FONT",
            FileFormat::Office { .. } => "OFFICE",
            FileFormat::ArchiveSecurity { .. } => "ARCHIVE",
            FileFormat::Model3D { .. } => "3D / CAD",
            FileFormat::Image { .. } => "IMAGE",
            FileFormat::Pdf => "PDF",
            FileFormat::Data { .. } => "DATA",
            FileFormat::Electronics { .. } => "EDA / HW",
            FileFormat::Binary { .. } => "BINARY",
            FileFormat::System { .. } => "SYSTEM",
            FileFormat::Text { .. } => "TEXT",
            FileFormat::UnsupportedPhase { .. } => "FILE",
        };
        draw_category_badge(&mut fb, w, h, vx0, vy0, vw, vh, &ext_upper, cat_label, chamfer);
    }

    // 3. Draw bottom filename strip (matching UFO - Neo sidebar metadata preview card)
    let file_name = input
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("FILE")
        .to_ascii_uppercase();
    let font_scale = if dim >= 220 { 2 } else { 1 };
    let char_w = 6 * font_scale;
    let max_chars = ((w.saturating_sub(pad * 2 + chamfer / 2)) / char_w).max(6);
    let label = if file_name.chars().count() > max_chars {
        let trunc: String = file_name.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}~", trunc)
    } else {
        file_name
    };
    let text_y = h.saturating_sub(footer_h) + (footer_h.saturating_sub(7 * font_scale)) / 2;
    draw_text_5x7(&mut fb, w, h, pad + 6, text_y, &label, TEXT_LIGHT, font_scale, chamfer);

    // Small acid-lime accent bar on bottom-left
    let bar_h = (footer_h / 2).max(8);
    fill_rect_clipped(
        &mut fb,
        w,
        h,
        pad,
        h.saturating_sub(footer_h) + (footer_h.saturating_sub(bar_h)) / 2,
        3,
        bar_h,
        ACCENT,
        chamfer,
    );

    Ok(fb)
}

fn read_head_bytes(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; limit];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

#[inline]
fn inside_chamfer(x: usize, y: usize, w: usize, h: usize, chamfer: usize) -> bool {
    if x + y < chamfer {
        return false;
    }
    let rx = w.saturating_sub(1).saturating_sub(x);
    let ry = h.saturating_sub(1).saturating_sub(y);
    if rx + ry < chamfer {
        return false;
    }
    true
}

fn draw_chamfered_card(
    fb: &mut [u8],
    w: usize,
    h: usize,
    chamfer: usize,
    fill: [u8; 4],
    accent: [u8; 4],
    border: [u8; 4],
) {
    let bw = 2usize;
    for y in 0..h {
        for x in 0..w {
            if !inside_chamfer(x, y, w, h, chamfer) {
                continue;
            }
            let rx = w - 1 - x;
            let ry = h - 1 - y;
            let on_tl_chamfer = x + y < chamfer + bw + 1;
            let on_br_chamfer = rx + ry < chamfer + bw + 1;
            let on_edge = x < bw || y < bw || rx < bw || ry < bw;
            let col = if on_tl_chamfer || on_br_chamfer {
                accent
            } else if on_edge {
                border
            } else {
                fill
            };
            let idx = (y * w + x) * 4;
            fb[idx..idx + 4].copy_from_slice(&col);
        }
    }
}

fn fill_rect_clipped(
    fb: &mut [u8],
    w: usize,
    h: usize,
    rx: usize,
    ry: usize,
    rw: usize,
    rh: usize,
    col: [u8; 4],
    chamfer: usize,
) {
    let x1 = (rx + rw).min(w);
    let y1 = (ry + rh).min(h);
    for y in ry..y1 {
        for x in rx..x1 {
            if !inside_chamfer(x, y, w, h, chamfer) {
                continue;
            }
            let idx = (y * w + x) * 4;
            fb[idx..idx + 4].copy_from_slice(&col);
        }
    }
}

fn blit_rgba_clipped(
    fb: &mut [u8],
    w: usize,
    h: usize,
    dx: usize,
    dy: usize,
    src: &[u8],
    sw: usize,
    sh: usize,
    chamfer: usize,
) {
    for y in 0..sh {
        let ty = dy + y;
        if ty >= h {
            break;
        }
        for x in 0..sw {
            let tx = dx + x;
            if tx >= w || !inside_chamfer(tx, ty, w, h, chamfer) {
                continue;
            }
            let si = (y * sw + x) * 4;
            if si + 3 >= src.len() {
                continue;
            }
            let a = src[si + 3] as u32;
            if a == 0 {
                continue;
            }
            let di = (ty * w + tx) * 4;
            if a == 255 {
                fb[di..di + 4].copy_from_slice(&src[si..si + 4]);
            } else {
                let ia = 255 - a;
                fb[di] = ((src[si] as u32 * a + fb[di] as u32 * ia) / 255) as u8;
                fb[di + 1] = ((src[si + 1] as u32 * a + fb[di + 1] as u32 * ia) / 255) as u8;
                fb[di + 2] = ((src[si + 2] as u32 * a + fb[di + 2] as u32 * ia) / 255) as u8;
                fb[di + 3] = 255;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_letterboxed(
    fb: &mut [u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    src: &[u8],
    sw: usize,
    sh: usize,
    chamfer: usize,
) {
    if sw == 0 || sh == 0 || src.len() < sw * sh * 4 {
        return;
    }
    let scale = (vw as f32 / sw as f32).min(vh as f32 / sh as f32);
    let dw = ((sw as f32 * scale).round() as usize).clamp(1, vw);
    let dh = ((sh as f32 * scale).round() as usize).clamp(1, vh);
    let ox = vx + (vw - dw) / 2;
    let oy = vy + (vh - dh) / 2;

    for y in 0..dh {
        let ty = oy + y;
        if ty >= h {
            continue;
        }
        let fy = (y as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5;
        let y0 = (fy.floor().max(0.0) as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);

        for x in 0..dw {
            let tx = ox + x;
            if tx >= w || !inside_chamfer(tx, ty, w, h, chamfer) {
                continue;
            }
            let fx = (x as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5;
            let x0 = (fx.floor().max(0.0) as usize).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;

            let mut px = [0u8; 4];
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - wx) + src[i10 + c] as f32 * wx;
                let bot = src[i01 + c] as f32 * (1.0 - wx) + src[i11 + c] as f32 * wx;
                px[c] = (top * (1.0 - wy) + bot * wy).clamp(0.0, 255.0) as u8;
            }
            let a = px[3] as u32;
            let di = (ty * w + tx) * 4;
            if a == 255 {
                fb[di..di + 4].copy_from_slice(&px);
            } else if a > 0 {
                let ia = 255 - a;
                fb[di] = ((px[0] as u32 * a + fb[di] as u32 * ia) / 255) as u8;
                fb[di + 1] = ((px[1] as u32 * a + fb[di + 1] as u32 * ia) / 255) as u8;
                fb[di + 2] = ((px[2] as u32 * a + fb[di + 2] as u32 * ia) / 255) as u8;
                fb[di + 3] = 255;
            }
        }
    }
}

/// Fast headless CPU Z-buffered studio-lit 3D/CAD isometric rasterizer for thumbnails.
fn rasterize_model3d_preview(model: &LoadedModel3D, fb: &mut [u8], w: usize, h: usize) -> bool {
    if model.meshes.is_empty() && model.splats.is_empty() {
        return false;
    }

    // Subtle dark gradient backdrop inside 3D preview viewport
    for y in 0..h {
        let t = y as f32 / h.max(1) as f32;
        let v = (14.0 + 12.0 * (1.0 - t)) as u8;
        for x in 0..w {
            let i = (y * w + x) * 4;
            fb[i] = v;
            fb[i + 1] = v + 1;
            fb[i + 2] = v + 4;
            fb[i + 3] = 255;
        }
    }

    let mut zbuf = vec![f32::INFINITY; w * h];

    // Resolve node world transforms
    let mut node_worlds = vec![MAT4_ID; model.nodes.len()];
    let mut resolved = vec![false; model.nodes.len()];
    for _ in 0..model.nodes.len().max(1) {
        let mut prog = false;
        for i in 0..model.nodes.len() {
            if resolved[i] {
                continue;
            }
            let n = &model.nodes[i];
            let local = n
                .local_matrix
                .unwrap_or_else(|| trs_to_mat4(n.rest_t, n.rest_r, n.rest_s));
            match n.parent {
                None => {
                    node_worlds[i] = local;
                    resolved[i] = true;
                    prog = true;
                }
                Some(pi) if pi < model.nodes.len() && resolved[pi] => {
                    node_worlds[i] = mat4_mul(node_worlds[pi], local);
                    resolved[i] = true;
                    prog = true;
                }
                _ => {}
            }
        }
        if !prog {
            break;
        }
    }

    // Hero isometric 3/4 camera basis
    let yaw: f32 = 0.62;
    let pitch: f32 = 0.40;
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let right = [cy, 0.0, -sy];
    let up = [-sy * sp, cp, -cy * sp];
    let dir = [sy * cp, sp, cy * cp]; // toward camera
    let cam_dist = 2.65_f32;
    let scale = (w.min(h) as f32) * 0.92;
    let cx = w as f32 * 0.5;
    let cy_scr = h as f32 * 0.52;

    let center = model.center;
    let inv_r = 1.0 / model.radius.max(1e-5);

    let project = |p: [f32; 3]| -> Option<(f32, f32, f32)> {
        let np = [
            (p[0] - center[0]) * inv_r,
            (p[1] - center[1]) * inv_r,
            (p[2] - center[2]) * inv_r,
        ];
        let z_cam = cam_dist - (np[0] * dir[0] + np[1] * dir[1] + np[2] * dir[2]);
        if z_cam < 0.15 {
            return None;
        }
        let vx = np[0] * right[0] + np[1] * right[1] + np[2] * right[2];
        let vy = np[0] * up[0] + np[1] * up[1] + np[2] * up[2];
        let persp = scale / z_cam;
        Some((cx + vx * persp, cy_scr - vy * persp, z_cam))
    };

    let l_key = normalize3([0.55, 0.82, 0.65]);
    let l_fill = normalize3([-0.70, 0.35, -0.55]);
    let mut drew_any = false;

    for mesh in &model.meshes {
        if mesh.primitive_mode != PrimitiveMode3D::Triangles || mesh.indices.len() < 3 {
            continue;
        }
        let world_m = mesh
            .node_idx
            .and_then(|ni| node_worlds.get(ni).copied())
            .unwrap_or(MAT4_ID);
        let mat_col = mesh
            .material_idx
            .and_then(|mi| model.materials.get(mi))
            .map(|m| m.base_color)
            .unwrap_or([0.82, 0.85, 0.90, 1.0]);

        let tri_count = mesh.indices.len() / 3;
        let step = (tri_count / 35_000).max(1); // Keep thumbnailing under ~40ms even on 1M-tri meshes

        for ti in (0..tri_count).step_by(step) {
            let i0 = mesh.indices[ti * 3] as usize;
            let i1 = mesh.indices[ti * 3 + 1] as usize;
            let i2 = mesh.indices[ti * 3 + 2] as usize;
            if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() || i2 >= mesh.positions.len() {
                continue;
            }
            let p0 = if mesh.node_idx.is_some() { mat4_mul_point(&world_m, mesh.positions[i0]) } else { mesh.positions[i0] };
            let p1 = if mesh.node_idx.is_some() { mat4_mul_point(&world_m, mesh.positions[i1]) } else { mesh.positions[i1] };
            let p2 = if mesh.node_idx.is_some() { mat4_mul_point(&world_m, mesh.positions[i2]) } else { mesh.positions[i2] };

            let (Some(s0), Some(s1), Some(s2)) = (project(p0), project(p1), project(p2)) else {
                continue;
            };

            let area = (s1.0 - s0.0) * (s2.1 - s0.1) - (s1.1 - s0.1) * (s2.0 - s0.0);
            if area.abs() < 0.1 {
                continue;
            }

            let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let mut n = normalize3([
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ]);
            if dot3(n, dir) < 0.0 {
                n = [-n[0], -n[1], -n[2]];
            }

            let vc = mesh
                .colors
                .get(i0)
                .map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0])
                .unwrap_or([1.0, 1.0, 1.0]);
            let base = [mat_col[0] * vc[0], mat_col[1] * vc[1], mat_col[2] * vc[2]];

            let ndl1 = dot3(n, l_key).max(0.0);
            let ndl2 = dot3(n, l_fill).max(0.0);
            let ndv = dot3(n, dir).max(0.0);
            let rim = (1.0 - ndv).powf(2.6) * 0.28;

            let r = ((base[0] * (0.24 + 0.85 * ndl1 + 0.28 * ndl2) + 0.78 * rim).clamp(0.0, 1.0) * 255.0) as u8;
            let g = ((base[1] * (0.25 + 0.84 * ndl1 + 0.30 * ndl2) + 0.99 * rim).clamp(0.0, 1.0) * 255.0) as u8;
            let b = ((base[2] * (0.28 + 0.80 * ndl1 + 0.36 * ndl2) + 0.04 * rim).clamp(0.0, 1.0) * 255.0) as u8;

            let min_x = s0.0.min(s1.0).min(s2.0).floor().max(0.0) as usize;
            let max_x = (s0.0.max(s1.0).max(s2.0).ceil() as usize).min(w.saturating_sub(1));
            let min_y = s0.1.min(s1.1).min(s2.1).floor().max(0.0) as usize;
            let max_y = (s0.1.max(s1.1).max(s2.1).ceil() as usize).min(h.saturating_sub(1));
            let inv_area = 1.0 / area;

            for py in min_y..=max_y {
                let fy = py as f32 + 0.5;
                for px in min_x..=max_x {
                    let fx = px as f32 + 0.5;
                    let w0 = ((s1.0 - fx) * (s2.1 - fy) - (s1.1 - fy) * (s2.0 - fx)) * inv_area;
                    let w1 = ((s2.0 - fx) * (s0.1 - fy) - (s2.1 - fy) * (s0.0 - fx)) * inv_area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        let z = w0 * s0.2 + w1 * s1.2 + w2 * s2.2;
                        let idx = py * w + px;
                        if z < zbuf[idx] {
                            zbuf[idx] = z;
                            let pi = idx * 4;
                            fb[pi] = r;
                            fb[pi + 1] = g;
                            fb[pi + 2] = b;
                            fb[pi + 3] = 255;
                            drew_any = true;
                        }
                    }
                }
            }
        }
    }

    // Fallback for Gaussian splat / point cloud files
    if !drew_any && !model.splats.is_empty() {
        let step = (model.splats.len() / 25_000).max(1);
        for sp_pt in model.splats.iter().step_by(step) {
            if let Some((sx, sy, z)) = project(sp_pt.pos) {
                let px = sx as isize;
                let py = sy as isize;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let tx = px + dx;
                        let ty = py + dy;
                        if tx >= 0 && ty >= 0 && (tx as usize) < w && (ty as usize) < h {
                            let idx = ty as usize * w + tx as usize;
                            if z < zbuf[idx] {
                                zbuf[idx] = z;
                                let pi = idx * 4;
                                fb[pi] = sp_pt.color[0];
                                fb[pi + 1] = sp_pt.color[1];
                                fb[pi + 2] = sp_pt.color[2];
                                fb[pi + 3] = 255;
                                drew_any = true;
                            }
                        }
                    }
                }
            }
        }
    }

    drew_any
}

fn draw_code_preview(
    fb: &mut [u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    text: &str,
    chamfer: usize,
) {
    let mut y = vy + 8;
    let max_chars = ((vw.saturating_sub(14)) / 6).max(8);
    for (li, line) in text.lines().take(24).enumerate() {
        if y + 8 >= vy + vh {
            break;
        }
        let col = if line.trim_start().starts_with("//") || line.trim_start().starts_with('#') {
            TEXT_MUTED
        } else if li % 4 == 0 {
            ACCENT
        } else {
            TEXT_LIGHT
        };
        let snippet: String = line.chars().take(max_chars).collect();
        draw_text_5x7(fb, w, h, vx + 8, y, &snippet, col, 1, chamfer);
        y += 10;
    }
}

fn draw_category_badge(
    fb: &mut [u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    ext: &str,
    cat: &str,
    chamfer: usize,
) {
    let ext_scale = if vw >= 160 && ext.len() <= 5 { 4 } else if vw >= 120 { 3 } else { 2 };
    let ext_w = ext.len() * 6 * ext_scale;
    let ex = vx + vw.saturating_sub(ext_w) / 2;
    let ey = vy + vh / 2 - (7 * ext_scale) / 2 - 8;
    draw_text_5x7(fb, w, h, ex, ey, ext, ACCENT, ext_scale, chamfer);

    let cat_scale = if vw >= 160 { 2 } else { 1 };
    let cat_w = cat.len() * 6 * cat_scale;
    let cx = vx + vw.saturating_sub(cat_w) / 2;
    let cy = ey + 7 * ext_scale + 10;
    draw_text_5x7(fb, w, h, cx, cy, cat, TEXT_MUTED, cat_scale, chamfer);
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-6 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Crisp built-in 5x7 ASCII bitmap font (zero external font dependencies for instant thumbnailing).
#[allow(clippy::too_many_arguments)]
fn draw_text_5x7(
    fb: &mut [u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    col: [u8; 4],
    scale: usize,
    chamfer: usize,
) {
    let mut cx = x0;
    for ch in text.chars() {
        let glyph = glyph_5x7(ch.to_ascii_uppercase());
        for (row, &bits) in glyph.iter().enumerate() {
            for col_i in 0..5 {
                if (bits & (1 << (4 - col_i))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let tx = cx + col_i * scale + sx;
                            let ty = y0 + row * scale + sy;
                            if tx < w && ty < h && inside_chamfer(tx, ty, w, h, chamfer) {
                                let idx = (ty * w + tx) * 4;
                                fb[idx..idx + 4].copy_from_slice(&col);
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
        if cx >= w {
            break;
        }
    }
}

fn glyph_5x7(c: char) -> [u8; 7] {
    match c {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '~' => [0x00, 0x00, 0x0D, 0x16, 0x00, 0x00, 0x00],
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x00, 0x0E, 0x01, 0x06, 0x04, 0x00, 0x04],
    }
}

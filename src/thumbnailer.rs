//! Headless OS Thumbnail Renderer for Windows Explorer (COM ShellEx) & Linux (.thumbnailer).
//!
//! Invoked via:
//!   `ufo-neo --thumbnail <input_path> <output_png_path> [size]`
//!   `ufo-neo --thumbnail-bgra <input_path> <output_bgra_path> [size]`
//!
//! Renders UFO - Neo's signature minimal category-shaped dark-card thumbnails with crisp
//! white outlines, live content previews (3D/CAD isometric rasterizer, images/SVG/HDR/EXR/PSD,
//! PDF page 1, video frame via FFmpeg when available, code/hex/data lines, font specimen),
//! and bold acid-lime `#C8FD04` extension pill badges.

use crate::detector::{detect_format, FileFormat, Model3DKind};
use crate::viewers::image_decode::decode_image_file;
use crate::viewers::model3d_decode::{
    decode_model3d_file, mat4_mul, mat4_mul_point, trs_to_mat4, LoadedModel3D, PrimitiveMode3D,
    MAT4_ID,
};
use crate::viewers::pdf_viewer::LoadedPdf;
use std::path::Path;

const MAX_READ_BYTES: u64 = 128 * 1024 * 1024; // 128 MB safety cap for fast Explorer thumbnailing

const BG_DARK: [u8; 4] = [0x11, 0x13, 0x17, 0xFF];
const BG_DEEP: [u8; 4] = [0x0A, 0x0B, 0x0E, 0xFF];
const OUTLINE_WHITE: [u8; 4] = [0xF0, 0xF2, 0xF6, 0xFF];
const ACCENT_LIME: [u8; 4] = [0xC8, 0xFD, 0x04, 0xFF];
const INK_BLACK: [u8; 4] = [0x08, 0x09, 0x0A, 0xFF];
const TEXT_LIGHT: [u8; 4] = [0xE8, 0xEB, 0xF2, 0xFF];
const TEXT_MUTED: [u8; 4] = [0x82, 0x89, 0x98, 0xFF];
const LINE_DIM: [u8; 4] = [0x2A, 0x2F, 0x3A, 0xFF];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThumbStyle {
    DocPortrait,      // 01 Documents & E-Books (PDF, MD, TXT, EPUB) - mid lime ribbon
    PhotoLandscape,   // 02 Raster & Photo (JPG, PNG, WEBP, PSD, HDR)
    VectorSquare,     // 03 Vector & Design (SVG, AI, FIG, EPS) - checkerboard backdrop
    MeshHexagon,      // 04 3D Models & Meshes (OBJ, GLB, GLTF, FBX, PLY)
    CadOctagon,       // 05 CAD & Engineering (STEP, STP, IGES, DXF)
    PrintDiamond,     // 06 3D Print & CNC (STL, 3MF, GCODE)
    AudioVinyl,       // 07 Audio & Sound (MP3, WAV, FLAC, M4A, OGG)
    VideoLandscape,   // 08 Video & Film (MP4, MKV, MOV, WEBM) - center play icon
    CodeSquare,       // 09 Source Code (RS, PY, JS, TS, C, CPP, JAVA)
    BinaryHexagon,    // 10 Compiled & Binaries (EXE, ELF, BIN, SO)
    WebBrowser,       // 11 Web & Internet (HTML, CSS, URL)
    DataOctagon,      // 12 Data & Databases (CSV, JSON, SQLITE, PARQUET)
    FontSquare,       // 13 Fonts & Typography (TTF, OTF, WOFF, WOFF2)
    OfficeLandscape,  // 14 Office & Slides (PPTX, XLSX, DOCX) - top lime header
    OsWindowsOctagon, // 15 OS & Windows (DLL, SYS, MSI)
    LinuxDiskSquare,  // 16 Linux & Disk Images (ISO, IMG, DEB, RPM)
    ArchiveFolder,    // 17 Archives & Packages (ZIP, 7Z, TAR, RAR)
    ElectronicsOct,   // 18 Electronics & PCB (PCB, KICAD_PCB, GBR, HEX)
    GameCartridge,    // 19 Game Dev & Mods (GODOT, UNITY, PAK, UASSET)
    SecurityShield,   // 20 Network & Security (PEM, CRT, KEY, CER)
    MobilePhone,      // 21 Android & Apple Dev (APK, IPA, AAB) - mid lime ribbon
    DevConfigOct,     // 22 Dev Tools & Build (YAML, YML, TOML, INI)
    GenericDogEar,    // 23 Generic / Misc
}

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

fn classify_thumb_style(format: &FileFormat, ext_lower: &str) -> ThumbStyle {
    match ext_lower {
        "stl" | "3mf" | "gcode" | "nc" => return ThumbStyle::PrintDiamond,
        "step" | "stp" | "iges" | "igs" | "dxf" | "dwg" | "fcstd" | "sldprt" | "sldasm" => {
            return ThumbStyle::CadOctagon
        }
        "html" | "htm" | "css" | "scss" | "url" | "webloc" => return ThumbStyle::WebBrowser,
        "dll" | "sys" | "msi" | "drv" | "reg" | "lnk" => return ThumbStyle::OsWindowsOctagon,
        "iso" | "img" | "deb" | "rpm" | "appimage" | "dmg" | "vdi" | "qcow2" => {
            return ThumbStyle::LinuxDiskSquare
        }
        "apk" | "ipa" | "aab" | "xapk" => return ThumbStyle::MobilePhone,
        "pem" | "crt" | "cer" | "key" | "pub" | "p12" | "pfx" | "jks" | "pcap" | "pcapng" => {
            return ThumbStyle::SecurityShield
        }
        "godot" | "tscn" | "tres" | "unity" | "uasset" | "uproject" | "pak" | "vpk" | "wad"
        | "shader" | "glsl" | "wgsl" | "hlsl" => return ThumbStyle::GameCartridge,
        "yaml" | "yml" | "toml" | "ini" | "cfg" | "env" | "dockerfile" | "makefile" => {
            return ThumbStyle::DevConfigOct
        }
        "epub" | "mobi" | "azw3" | "rtf" | "md" | "txt" | "tex" | "log" => {
            return ThumbStyle::DocPortrait
        }
        _ => {}
    }

    match format {
        FileFormat::Pdf => ThumbStyle::DocPortrait,
        FileFormat::Image { kind, .. } => {
            if kind.is_vector() {
                ThumbStyle::VectorSquare
            } else {
                ThumbStyle::PhotoLandscape
            }
        }
        FileFormat::Model3D { kind, .. } => match kind {
            Model3DKind::Step
            | Model3DKind::Iges
            | Model3DKind::Brep
            | Model3DKind::Dxf
            | Model3DKind::Dwg
            | Model3DKind::Ifc
            | Model3DKind::FreeCad
            | Model3DKind::CadNative => ThumbStyle::CadOctagon,
            Model3DKind::Stl | Model3DKind::ThreeMf | Model3DKind::Gcode => {
                ThumbStyle::PrintDiamond
            }
            _ => ThumbStyle::MeshHexagon,
        },
        FileFormat::Audio { .. } => ThumbStyle::AudioVinyl,
        FileFormat::Video { .. } => ThumbStyle::VideoLandscape,
        FileFormat::Font { .. } => ThumbStyle::FontSquare,
        FileFormat::Office { .. } => ThumbStyle::OfficeLandscape,
        FileFormat::ArchiveSecurity { .. } => ThumbStyle::ArchiveFolder,
        FileFormat::Data { .. } => ThumbStyle::DataOctagon,
        FileFormat::Electronics { .. } => ThumbStyle::ElectronicsOct,
        FileFormat::Binary { .. } => ThumbStyle::BinaryHexagon,
        FileFormat::System { .. } => ThumbStyle::OsWindowsOctagon,
        FileFormat::Text { .. } => ThumbStyle::CodeSquare,
        FileFormat::UnsupportedPhase { .. } => ThumbStyle::GenericDogEar,
    }
}

/// Render a square `dim x dim` category-shaped minimal UFO - Neo thumbnail for `input`.
pub fn render_file_thumbnail_card(input: &Path, dim: u32) -> Result<Vec<u8>, String> {
    let w = dim as usize;
    let h = dim as usize;
    let mut fb = vec![0u8; w * h * 4]; // Transparent outside silhouette

    // Read file bytes safely (cap for massive videos/archives so Explorer never stalls)
    let file_len = std::fs::metadata(input).map(|m| m.len()).unwrap_or(0);
    let bytes = if file_len > MAX_READ_BYTES {
        read_head_bytes(input, 65_536).unwrap_or_default()
    } else {
        std::fs::read(input).unwrap_or_default()
    };

    let format = detect_format(input, &bytes);
    let ext_lower = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let ext_badge = if ext_lower.is_empty() {
        "FILE".to_string()
    } else {
        let up = ext_lower.to_ascii_uppercase();
        if up.len() > 6 {
            up[..6].to_string()
        } else {
            up
        }
    };

    let style = classify_thumb_style(&format, &ext_lower);
    let df = dim as f32;
    let stroke_w = (df * 0.024).clamp(2.0, 5.5);

    // 1. Precompute interior mask & draw dark backdrop
    let mut inner_mask = vec![0u8; w * h];
    for y in 0..h {
        let ny = (y as f32 + 0.5) / df;
        for x in 0..w {
            let nx = (x as f32 + 0.5) / df;
            let d = eval_shape_sdf(style, nx, ny) * df;
            let fill_a = clamp01(0.5 - d);
            if fill_a > 0.0 {
                let inner_a = clamp01(0.5 - (d + stroke_w * 0.7));
                inner_mask[y * w + x] = (inner_a * 255.0) as u8;
                // Subtle studio vertical gradient inside dark card
                let g = 1.0 - ny * 0.35;
                let bg = [
                    (BG_DARK[0] as f32 * g + BG_DEEP[0] as f32 * (1.0 - g)) as u8,
                    (BG_DARK[1] as f32 * g + BG_DEEP[1] as f32 * (1.0 - g)) as u8,
                    (BG_DARK[2] as f32 * g + BG_DEEP[2] as f32 * (1.0 - g)) as u8,
                    (fill_a * 255.0) as u8,
                ];
                blend_px(&mut fb, w, x, y, bg);
            }
        }
    }

    // 2. Compute content viewport box for this silhouette
    let (vx0, vy0, vx1, vy1) = content_bounds(style, w, h);
    let vw = vx1.saturating_sub(vx0).max(16);
    let vh = vy1.saturating_sub(vy0).max(16);

    // Vector checkerboard backdrop for Category 03
    if style == ThumbStyle::VectorSquare {
        let cell = (dim / 20).max(6) as usize;
        for y in vy0..vy1 {
            for x in vx0..vx1 {
                if inner_mask[y * w + x] == 0 {
                    continue;
                }
                let dark = ((x / cell) + (y / cell)) % 2 == 0;
                let v = if dark { 0x18 } else { 0x24 };
                let idx = (y * w + x) * 4;
                fb[idx] = v;
                fb[idx + 1] = v;
                fb[idx + 2] = v + 2;
                fb[idx + 3] = 255;
            }
        }
    }

    // 3. Render live content preview clipped to interior mask
    let mut rendered_live = false;
    match format {
        FileFormat::Image { kind, .. } => {
            if let Ok(img) = decode_image_file(input, &bytes, kind) {
                if let Some(src) = img.current_rgba(0) {
                    // Use "fit" mode for all image thumbnails & synced previews so nothing is cropped
                    let cover = false;
                    blit_masked(
                        &mut fb,
                        &inner_mask,
                        w,
                        h,
                        vx0,
                        vy0,
                        vw,
                        vh,
                        src,
                        img.width as usize,
                        img.height as usize,
                        cover,
                    );
                    rendered_live = true;
                }
            }
        }
        FileFormat::Model3D { kind, .. } => {
            if let Ok(model) = decode_model3d_file(input, &bytes, kind) {
                let mut m_fb = vec![0u8; vw * vh * 4];
                if rasterize_model3d_preview(&model, &mut m_fb, vw, vh) {
                    blit_rgba_masked(&mut fb, &inner_mask, w, h, vx0, vy0, &m_fb, vw, vh);
                    rendered_live = true;
                }
            }
        }
        FileFormat::Pdf => {
            if let Ok(mut doc) = LoadedPdf::from_bytes(bytes.clone()) {
                doc.rasterize_page(0, 0.75);
                if doc.cached_width > 0 && doc.cached_height > 0 && !doc.raw_page_rgba.is_empty() {
                    blit_masked(
                        &mut fb,
                        &inner_mask,
                        w,
                        h,
                        vx0,
                        vy0,
                        vw,
                        vh,
                        &doc.raw_page_rgba,
                        doc.cached_width as usize,
                        doc.cached_height as usize,
                        false,
                    );
                    rendered_live = true;
                }
            }
        }
        FileFormat::Video { .. } => {
            if let Some((fw, fh, frame_rgba)) = try_grab_video_frame(input) {
                blit_masked(
                    &mut fb,
                    &inner_mask,
                    w,
                    h,
                    vx0,
                    vy0,
                    vw,
                    vh,
                    &frame_rgba,
                    fw,
                    fh,
                    true,
                );
                rendered_live = true;
            }
        }
        FileFormat::Text { .. } => {
            if let Ok(text) = std::str::from_utf8(&bytes[..bytes.len().min(4096)]) {
                draw_code_lines_masked(&mut fb, &inner_mask, w, h, vx0, vy0, vw, vh, text);
                rendered_live = true;
            }
        }
        _ => {}
    }

    // 4. Category-specific crisp minimalist interior motifs (either as primary visual or subtle overlay)
    draw_category_interior(
        &mut fb,
        &inner_mask,
        w,
        h,
        style,
        rendered_live,
        &bytes,
        vx0,
        vy0,
        vw,
        vh,
    );

    // 5. Crisp white/light anti-aliased silhouette outline stroke
    for y in 0..h {
        let ny = (y as f32 + 0.5) / df;
        for x in 0..w {
            let nx = (x as f32 + 0.5) / df;
            let d = eval_shape_sdf(style, nx, ny) * df;
            let dist_to_edge = (d + stroke_w * 0.5).abs();
            let edge_a = clamp01(stroke_w * 0.5 + 0.6 - dist_to_edge);
            if edge_a > 0.0 {
                let col = [
                    OUTLINE_WHITE[0],
                    OUTLINE_WHITE[1],
                    OUTLINE_WHITE[2],
                    (edge_a * 255.0) as u8,
                ];
                blend_px(&mut fb, w, x, y, col);
            }
        }
    }

    // Dog-ear fold crease line for GenericDogEar
    if style == ThumbStyle::GenericDogEar {
        let fx = (df * 0.68) as i32;
        let fy = (df * 0.28) as i32;
        let x1 = (df * 0.84) as i32;
        let y0 = (df * 0.10) as i32;
        draw_thick_line(&mut fb, w, h, fx, y0, fx, fy, stroke_w * 0.8, OUTLINE_WHITE);
        draw_thick_line(&mut fb, w, h, fx, fy, x1, fy, stroke_w * 0.8, OUTLINE_WHITE);
    }

    // 6. Signature Acid-Lime `#C8FD04` Extension Pill Badge (overlaps silhouette edge cleanly)
    draw_extension_badge(&mut fb, w, h, style, &ext_badge);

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

/// Optional fast single-frame grab via system `ffmpeg` for video files (fails cleanly if absent).
fn try_grab_video_frame(input: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let mut cmd = std::process::Command::new("ffmpeg");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let out = cmd
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            "00:00:01",
            "-i",
        ])
        .arg(input)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=320:-2",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let dyn_img = image::load_from_memory(&out.stdout).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (fw, fh) = rgba.dimensions();
    Some((fw as usize, fh as usize, rgba.into_raw()))
}

// =========================================================================
// SDF SILHOUETTE SHAPES (Normalized coordinates in [0.0, 1.0])
// =========================================================================

#[inline]
fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

#[inline]
fn sd_chamfered_box(px: f32, py: f32, bx: f32, by: f32, cut: f32) -> f32 {
    let ax = px.abs();
    let ay = py.abs();
    let box_d = (ax - bx).max(ay - by);
    let diag_d = ((ax - (bx - cut)) + (ay - (by - cut)) - cut) * 0.70710678;
    box_d.max(diag_d)
}

#[inline]
fn sd_hexagon_pointy(px: f32, py: f32, r: f32) -> f32 {
    let ax = px.abs();
    let ay = py.abs();
    let d1 = ax - r * 0.8660254;
    let d2 = (ax * 0.8660254 + ay * 0.5) - r * 0.8660254;
    d1.max(d2)
}

fn eval_shape_sdf(style: ThumbStyle, nx: f32, ny: f32) -> f32 {
    let cx = nx - 0.5;
    let cy = ny - 0.49;
    match style {
        ThumbStyle::DocPortrait => sd_rounded_box(cx, cy, 0.34, 0.43, 0.06),
        ThumbStyle::PhotoLandscape | ThumbStyle::VideoLandscape | ThumbStyle::OfficeLandscape => {
            sd_rounded_box(cx, cy, 0.44, 0.34, 0.06)
        }
        ThumbStyle::VectorSquare
        | ThumbStyle::CodeSquare
        | ThumbStyle::FontSquare
        | ThumbStyle::LinuxDiskSquare => sd_rounded_box(cx, cy, 0.40, 0.40, 0.07),
        ThumbStyle::MeshHexagon | ThumbStyle::BinaryHexagon => {
            sd_hexagon_pointy(cx, cy, 0.45)
        }
        ThumbStyle::CadOctagon
        | ThumbStyle::DataOctagon
        | ThumbStyle::OsWindowsOctagon
        | ThumbStyle::ElectronicsOct
        | ThumbStyle::DevConfigOct => sd_chamfered_box(cx, cy, 0.44, 0.35, 0.10),
        ThumbStyle::PrintDiamond => {
            // Rotate 45 degrees for diamond silhouette
            let rx = (cx + cy) * 0.70710678;
            let ry = (cy - cx) * 0.70710678;
            sd_rounded_box(rx, ry, 0.31, 0.31, 0.055)
        }
        ThumbStyle::AudioVinyl => (cx * cx + cy * cy).sqrt() - 0.42,
        ThumbStyle::WebBrowser => sd_rounded_box(cx, cy, 0.43, 0.36, 0.06),
        ThumbStyle::ArchiveFolder => {
            // Folder body + top-left tab union
            let body = sd_rounded_box(cx, cy - 0.04, 0.43, 0.33, 0.055);
            let tab = sd_rounded_box(cx + 0.18, cy + 0.30, 0.18, 0.09, 0.04);
            body.min(tab)
        }
        ThumbStyle::GameCartridge => {
            let base = sd_chamfered_box(cx, cy, 0.42, 0.38, 0.07);
            // Subtle bottom-center notch feel via chamfered upper shoulders
            base
        }
        ThumbStyle::SecurityShield => {
            // Pointed shield: rounded top shoulders, tapering smoothly to bottom point
            let ax = cx.abs();
            let top_d = -(ny - 0.09);
            let side_d = if ny < 0.56 {
                ax - 0.38
            } else {
                let t = (ny - 0.56) / 0.35;
                ax - (0.38 * (1.0 - t * t * 0.92)).max(0.02)
            };
            let bot_d = ny - 0.91;
            top_d.max(side_d).max(bot_d)
        }
        ThumbStyle::MobilePhone => sd_rounded_box(cx, cy, 0.28, 0.44, 0.08),
        ThumbStyle::GenericDogEar => {
            // Portrait doc with top-right 45-deg dog-ear cut
            let base = sd_rounded_box(cx, cy, 0.34, 0.41, 0.045);
            let cut = ((nx - 0.68) + (0.26 - ny)) * 0.70710678;
            base.max(cut)
        }
    }
}

fn content_bounds(style: ThumbStyle, w: usize, h: usize) -> (usize, usize, usize, usize) {
    let wf = w as f32;
    let hf = h as f32;
    let (x0, y0, x1, y1) = match style {
        ThumbStyle::DocPortrait => (0.18, 0.09, 0.82, 0.89),
        ThumbStyle::PhotoLandscape | ThumbStyle::VideoLandscape => (0.07, 0.16, 0.93, 0.81),
        ThumbStyle::OfficeLandscape => (0.08, 0.24, 0.92, 0.81),
        ThumbStyle::VectorSquare
        | ThumbStyle::CodeSquare
        | ThumbStyle::FontSquare
        | ThumbStyle::LinuxDiskSquare => (0.12, 0.11, 0.88, 0.86),
        ThumbStyle::MeshHexagon | ThumbStyle::BinaryHexagon => (0.14, 0.11, 0.86, 0.86),
        ThumbStyle::CadOctagon
        | ThumbStyle::DataOctagon
        | ThumbStyle::OsWindowsOctagon
        | ThumbStyle::ElectronicsOct
        | ThumbStyle::DevConfigOct => (0.09, 0.16, 0.91, 0.81),
        ThumbStyle::PrintDiamond => (0.17, 0.17, 0.83, 0.81),
        ThumbStyle::AudioVinyl => (0.12, 0.11, 0.88, 0.87),
        ThumbStyle::WebBrowser => (0.09, 0.24, 0.91, 0.82),
        ThumbStyle::ArchiveFolder => (0.10, 0.22, 0.90, 0.82),
        ThumbStyle::GameCartridge => (0.11, 0.14, 0.89, 0.83),
        ThumbStyle::SecurityShield => (0.18, 0.15, 0.82, 0.82),
        ThumbStyle::MobilePhone => (0.24, 0.12, 0.76, 0.86),
        ThumbStyle::GenericDogEar => (0.19, 0.12, 0.81, 0.85),
    };
    (
        (x0 * wf) as usize,
        (y0 * hf) as usize,
        (x1 * wf) as usize,
        (y1 * hf) as usize,
    )
}

// =========================================================================
// CATEGORY INTERIOR GRAPHICS & FALLBACK MOTIFS
// =========================================================================

#[allow(clippy::too_many_arguments)]
fn draw_category_interior(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    style: ThumbStyle,
    rendered_live: bool,
    bytes: &[u8],
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) {
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.49;
    let df = w as f32;

    match style {
        ThumbStyle::VideoLandscape => {
            // Subtle dark vignette + crisp translucent center play button triangle
            let r = df * 0.12;
            draw_circle_masked(fb, mask, w, h, cx, cy, r, [0x09, 0x0A, 0x0D, 165]);
            draw_circle_ring_masked(fb, mask, w, h, cx, cy, r, 2.0, [0xFF, 0xFF, 0xFF, 210]);
            let tri_r = r * 0.46;
            draw_play_triangle_masked(fb, mask, w, h, cx + tri_r * 0.16, cy, tri_r, [0xFF, 0xFF, 0xFF, 235]);
        }
        ThumbStyle::AudioVinyl => {
            // Concentric vinyl grooves + center acid-lime label ring & spindle hole
            let max_r = df * 0.38;
            for frac in [0.92f32, 0.80, 0.68, 0.56, 0.44] {
                draw_circle_ring_masked(fb, mask, w, h, cx, cy, max_r * frac, 1.1, LINE_DIM);
            }
            draw_circle_masked(fb, mask, w, h, cx, cy, max_r * 0.30, [0x1D, 0x20, 0x28, 255]);
            draw_circle_ring_masked(fb, mask, w, h, cx, cy, max_r * 0.30, 2.0, ACCENT_LIME);
            draw_circle_masked(fb, mask, w, h, cx, cy, max_r * 0.09, BG_DEEP);
        }
        ThumbStyle::BinaryHexagon => {
            // Live monospace hex dump of actual file bytes
            let mut y = vy + 10;
            let row_step = (vh / 9).max(10);
            let scale = if w >= 220 { 1 } else { 1 };
            for row in 0..8 {
                if y + 8 >= vy + vh {
                    break;
                }
                let off = row * 4;
                let mut line = format!("{:04X}:", off);
                for b_i in 0..4 {
                    if let Some(&b) = bytes.get(off + b_i) {
                        line.push_str(&format!(" {:02X}", b));
                    } else {
                        line.push_str(" --");
                    }
                }
                let col = if row == 0 { ACCENT_LIME } else { TEXT_MUTED };
                draw_text_5x7_masked(fb, mask, w, h, vx + 8, y, &line, col, scale);
                y += row_step;
            }
        }
        ThumbStyle::WebBrowser => {
            // Top browser chrome header bar + 3 window control dots
            let bar_y = (df * 0.21) as usize;
            draw_hline_masked(fb, mask, w, h, vx, vx + vw, bar_y, LINE_DIM);
            let dot_y = df * 0.168;
            let dot_r = (df * 0.015).max(2.0);
            for (i, col) in [
                [0xFF, 0x5F, 0x56, 255],
                [0xFF, 0xBD, 0x2E, 255],
                [0x27, 0xC9, 0x3F, 255],
            ]
            .iter()
            .enumerate()
            {
                draw_circle_masked(fb, mask, w, h, df * (0.14 + i as f32 * 0.048), dot_y, dot_r, *col);
            }
            if !rendered_live {
                draw_placeholder_lines(fb, mask, w, h, vx + 8, bar_y + 10, vw.saturating_sub(16), 5);
            }
        }
        ThumbStyle::DataOctagon => {
            // Miniature structured table grid (ID | KEY | VAL)
            let cols = 3usize;
            let rows = 5usize;
            let cw = vw / cols;
            let rh = (vh * 3 / 4) / rows.max(1);
            let ty0 = vy + 6;
            // Header row highlight
            fill_rect_masked(fb, mask, w, h, vx + 4, ty0, vw.saturating_sub(8), rh, [0x1C, 0x20, 0x2A, 255]);
            for r in 0..=rows {
                draw_hline_masked(fb, mask, w, h, vx + 4, vx + vw - 4, ty0 + r * rh, LINE_DIM);
            }
            for c in 1..cols {
                draw_vline_masked(fb, mask, w, h, vx + c * cw, ty0, ty0 + rows * rh, LINE_DIM);
            }
            draw_text_5x7_masked(fb, mask, w, h, vx + 10, ty0 + 4, "ID", ACCENT_LIME, 1);
            draw_text_5x7_masked(fb, mask, w, h, vx + cw + 8, ty0 + 4, "NAME", TEXT_LIGHT, 1);
            draw_text_5x7_masked(fb, mask, w, h, vx + cw * 2 + 8, ty0 + 4, "VAL", TEXT_LIGHT, 1);
        }
        ThumbStyle::FontSquare => {
            // Crisp large "Aa" specimen + alphabet line
            let big_scale = (w / 44).clamp(3, 7);
            let txt = "AA";
            let tw = txt.len() * 6 * big_scale;
            let tx = w.saturating_sub(tw) / 2;
            let ty = (df * 0.24) as usize;
            draw_text_5x7_masked(fb, mask, w, h, tx, ty, "AA", TEXT_LIGHT, big_scale);
            let sub = "ABCDEF 0123";
            let sub_scale = if w >= 200 { 2 } else { 1 };
            let sw = sub.len() * 6 * sub_scale;
            draw_text_5x7_masked(
                fb,
                mask,
                w,
                h,
                w.saturating_sub(sw) / 2,
                ty + 7 * big_scale + 12,
                sub,
                TEXT_MUTED,
                sub_scale,
            );
        }
        ThumbStyle::OfficeLandscape => {
            // Clean slide / sheet skeleton blocks below top lime header
            let y0 = (df * 0.34) as usize;
            draw_placeholder_lines(fb, mask, w, h, vx + 10, y0, vw.saturating_sub(20), 4);
        }
        ThumbStyle::OsWindowsOctagon => {
            // Crisp 2x2 window-pane grid
            let box_s = (df * 0.14) as usize;
            let gap = (df * 0.03) as usize;
            let gx = w / 2 - box_s - gap / 2;
            let gy = (df * 0.30) as usize;
            for r in 0..2 {
                for c in 0..2 {
                    fill_rect_masked(
                        fb,
                        mask,
                        w,
                        h,
                        gx + c * (box_s + gap),
                        gy + r * (box_s + gap),
                        box_s,
                        box_s,
                        [0x24, 0x2A, 0x36, 255],
                    );
                }
            }
        }
        ThumbStyle::LinuxDiskSquare => {
            // Terminal `>_` prompt + optical disc ring
            let sc = if w >= 200 { 3 } else { 2 };
            draw_text_5x7_masked(fb, mask, w, h, vx + 14, vy + 14, ">_", ACCENT_LIME, sc);
            draw_circle_ring_masked(fb, mask, w, h, cx + df * 0.10, cy + df * 0.04, df * 0.16, 2.0, TEXT_MUTED);
            draw_circle_ring_masked(fb, mask, w, h, cx + df * 0.10, cy + df * 0.04, df * 0.05, 1.5, OUTLINE_WHITE);
        }
        ThumbStyle::ArchiveFolder => {
            // File tree lines inside folder silhouette
            draw_placeholder_lines(fb, mask, w, h, vx + 12, vy + 14, vw.saturating_sub(24), 5);
        }
        ThumbStyle::ElectronicsOct => {
            // IC chip square + circuit trace pins
            let chip = (df * 0.24) as usize;
            let x0 = (w - chip) / 2;
            let y0 = ((df * 0.45) as usize).saturating_sub(chip / 2);
            fill_rect_masked(fb, mask, w, h, x0, y0, chip, chip, [0x1D, 0x22, 0x2C, 255]);
            for i in 0..4 {
                let py = y0 + (i + 1) * chip / 5;
                draw_hline_masked(fb, mask, w, h, x0.saturating_sub(14), x0, py, ACCENT_LIME);
                draw_hline_masked(fb, mask, w, h, x0 + chip, x0 + chip + 14, py, ACCENT_LIME);
            }
        }
        ThumbStyle::GameCartridge => {
            // Minimalist viewport crosshair / 3D grid reticle
            draw_circle_ring_masked(fb, mask, w, h, cx, cy - df * 0.03, df * 0.16, 1.8, TEXT_MUTED);
            draw_hline_masked(fb, mask, w, h, (cx - df * 0.22) as usize, (cx + df * 0.22) as usize, (cy - df * 0.03) as usize, LINE_DIM);
            draw_vline_masked(fb, mask, w, h, cx as usize, (cy - df * 0.22) as usize, (cy + df * 0.16) as usize, LINE_DIM);
        }
        ThumbStyle::SecurityShield => {
            // Keyhole / certificate lines inside shield
            draw_circle_ring_masked(fb, mask, w, h, cx, cy - df * 0.10, df * 0.08, 2.2, ACCENT_LIME);
            draw_placeholder_lines(fb, mask, w, h, vx + 14, (df * 0.50) as usize, vw.saturating_sub(28), 3);
        }
        ThumbStyle::MobilePhone => {
            // Subtle top speaker pill
            let sw = (df * 0.14) as usize;
            fill_rect_masked(fb, mask, w, h, (w - sw) / 2, (df * 0.11) as usize, sw, 3, TEXT_MUTED);
        }
        ThumbStyle::DevConfigOct | ThumbStyle::DocPortrait | ThumbStyle::GenericDogEar => {
            if !rendered_live {
                draw_placeholder_lines(fb, mask, w, h, vx + 10, vy + 12, vw.saturating_sub(20), 6);
            }
        }
        _ => {}
    }
}

fn draw_placeholder_lines(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    max_w: usize,
    count: usize,
) {
    let step = (h / 18).max(8);
    let bar_h = (h / 64).max(2);
    for i in 0..count {
        let y = y0 + i * step;
        if y + bar_h >= h {
            break;
        }
        let frac = match i % 4 {
            0 => 0.85,
            1 => 0.68,
            2 => 0.92,
            _ => 0.54,
        };
        let lw = ((max_w as f32) * frac) as usize;
        let col = if i == 0 { TEXT_MUTED } else { LINE_DIM };
        fill_rect_masked(fb, mask, w, h, x0, y, lw, bar_h, col);
    }
}

// =========================================================================
// ACID-LIME EXTENSION PILL / RIBBON BADGES
// =========================================================================

fn draw_extension_badge(fb: &mut [u8], w: usize, h: usize, style: ThumbStyle, ext: &str) {
    let df = w as f32;
    let font_scale = if w >= 220 {
        if ext.len() <= 4 { 3 } else { 2 }
    } else if w >= 120 {
        2
    } else {
        1
    };
    let text_w = ext.len() * 6 * font_scale - font_scale;
    let text_h = 7 * font_scale;

    let (bx, by, bw, bh, radius) = match style {
        // Full-width mid lime ribbon (01 Documents/PDF, 21 Mobile)
        ThumbStyle::DocPortrait => {
            let bw = df * 0.78;
            let bh = (text_h as f32 + df * 0.08).clamp(df * 0.15, df * 0.22);
            (df * 0.5, df * 0.48, bw, bh, bh * 0.26)
        }
        ThumbStyle::MobilePhone => {
            let bw = df * 0.64;
            let bh = (text_h as f32 + df * 0.07).clamp(df * 0.14, df * 0.20);
            (df * 0.5, df * 0.49, bw, bh, bh * 0.28)
        }
        // Top full-width lime header bar (14 Office/Slides)
        ThumbStyle::OfficeLandscape => {
            let bw = df * 0.84;
            let bh = (text_h as f32 + df * 0.06).clamp(df * 0.14, df * 0.20);
            (df * 0.5, df * 0.22, bw, bh, bh * 0.45)
        }
        // Bottom-center floating acid-lime stadium pill (all other categories)
        _ => {
            let pad_x = df * 0.085;
            let bw = (text_w as f32 + pad_x * 2.0).clamp(df * 0.34, df * 0.74);
            let bh = (text_h as f32 + df * 0.075).clamp(df * 0.15, df * 0.22);
            let cy = match style {
                ThumbStyle::PhotoLandscape
                | ThumbStyle::VideoLandscape
                | ThumbStyle::CadOctagon
                | ThumbStyle::DataOctagon
                | ThumbStyle::OsWindowsOctagon
                | ThumbStyle::ElectronicsOct
                | ThumbStyle::DevConfigOct
                | ThumbStyle::WebBrowser => df * 0.83,
                _ => df * 0.86,
            };
            (df * 0.5, cy, bw, bh, bh * 0.5)
        }
    };

    // Anti-aliased pill fill
    let x0 = ((bx - bw * 0.5 - 2.0).max(0.0)) as usize;
    let x1 = ((bx + bw * 0.5 + 2.0).min(w as f32)) as usize;
    let y0 = ((by - bh * 0.5 - 2.0).max(0.0)) as usize;
    let y1 = ((by + bh * 0.5 + 2.0).min(h as f32)) as usize;

    for y in y0..y1 {
        let py = y as f32 + 0.5 - by;
        for x in x0..x1 {
            let px = x as f32 + 0.5 - bx;
            let d = sd_rounded_box(px, py, bw * 0.5, bh * 0.5, radius);
            let a = clamp01(0.5 - d);
            if a > 0.0 {
                blend_px(
                    fb,
                    w,
                    x,
                    y,
                    [ACCENT_LIME[0], ACCENT_LIME[1], ACCENT_LIME[2], (a * 255.0) as u8],
                );
            }
        }
    }

    // Crisp bold black text centered inside pill (double-struck horizontally by 1px at scale>=2 for bold weight)
    let tx = (bx - text_w as f32 * 0.5).round().max(0.0) as usize;
    let ty = (by - text_h as f32 * 0.5).round().max(0.0) as usize;
    draw_text_5x7_unclipped(fb, w, h, tx, ty, ext, INK_BLACK, font_scale);
    if font_scale >= 2 {
        draw_text_5x7_unclipped(fb, w, h, tx + 1, ty, ext, INK_BLACK, font_scale);
    }
}

// =========================================================================
// LOW-LEVEL BLITTING & PRIMITIVES
// =========================================================================

#[inline]
fn blend_px(fb: &mut [u8], w: usize, x: usize, y: usize, col: [u8; 4]) {
    let a = col[3] as u32;
    if a == 0 {
        return;
    }
    let idx = (y * w + x) * 4;
    if a == 255 {
        fb[idx..idx + 4].copy_from_slice(&col);
        return;
    }
    let dst_a = fb[idx + 3] as u32;
    let out_a = a + (dst_a * (255 - a) + 127) / 255;
    if out_a == 0 {
        return;
    }
    for c in 0..3 {
        let num = col[c] as u32 * a + ((fb[idx + c] as u32 * dst_a * (255 - a)) / 255);
        fb[idx + c] = (num / out_a).min(255) as u8;
    }
    fb[idx + 3] = out_a.min(255) as u8;
}

fn fill_rect_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    rx: usize,
    ry: usize,
    rw: usize,
    rh: usize,
    col: [u8; 4],
) {
    let x1 = (rx + rw).min(w);
    let y1 = (ry + rh).min(h);
    for y in ry..y1 {
        for x in rx..x1 {
            let ma = mask[y * w + x] as u32;
            if ma == 0 {
                continue;
            }
            let eff_a = ((col[3] as u32 * ma) / 255) as u8;
            blend_px(fb, w, x, y, [col[0], col[1], col[2], eff_a]);
        }
    }
}

fn draw_hline_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    x0: usize,
    x1: usize,
    y: usize,
    col: [u8; 4],
) {
    if y >= h {
        return;
    }
    for x in x0..x1.min(w) {
        let ma = mask[y * w + x] as u32;
        if ma > 0 {
            blend_px(fb, w, x, y, [col[0], col[1], col[2], ((col[3] as u32 * ma) / 255) as u8]);
        }
    }
}

fn draw_vline_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    x: usize,
    y0: usize,
    y1: usize,
    col: [u8; 4],
) {
    if x >= w {
        return;
    }
    for y in y0..y1.min(h) {
        let ma = mask[y * w + x] as u32;
        if ma > 0 {
            blend_px(fb, w, x, y, [col[0], col[1], col[2], ((col[3] as u32 * ma) / 255) as u8]);
        }
    }
}

fn draw_circle_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    col: [u8; 4],
) {
    let x0 = (cx - r - 1.0).max(0.0) as usize;
    let x1 = (cx + r + 2.0).min(w as f32) as usize;
    let y0 = (cy - r - 1.0).max(0.0) as usize;
    let y1 = (cy + r + 2.0).min(h as f32) as usize;
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - cy;
        for x in x0..x1 {
            let ma = mask[y * w + x] as f32 / 255.0;
            if ma <= 0.0 {
                continue;
            }
            let dx = x as f32 + 0.5 - cx;
            let d = (dx * dx + dy * dy).sqrt() - r;
            let a = clamp01(0.5 - d) * ma * (col[3] as f32 / 255.0);
            if a > 0.0 {
                blend_px(fb, w, x, y, [col[0], col[1], col[2], (a * 255.0) as u8]);
            }
        }
    }
}

fn draw_circle_ring_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    thick: f32,
    col: [u8; 4],
) {
    let outer = r + thick + 1.0;
    let x0 = (cx - outer).max(0.0) as usize;
    let x1 = (cx + outer + 1.0).min(w as f32) as usize;
    let y0 = (cy - outer).max(0.0) as usize;
    let y1 = (cy + outer + 1.0).min(h as f32) as usize;
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - cy;
        for x in x0..x1 {
            let ma = mask[y * w + x] as f32 / 255.0;
            if ma <= 0.0 {
                continue;
            }
            let dx = x as f32 + 0.5 - cx;
            let d = ((dx * dx + dy * dy).sqrt() - r).abs();
            let a = clamp01(thick * 0.5 + 0.5 - d) * ma * (col[3] as f32 / 255.0);
            if a > 0.0 {
                blend_px(fb, w, x, y, [col[0], col[1], col[2], (a * 255.0) as u8]);
            }
        }
    }
}

fn draw_play_triangle_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    col: [u8; 4],
) {
    let p0 = (cx - r * 0.65, cy - r * 0.85);
    let p1 = (cx - r * 0.65, cy + r * 0.85);
    let p2 = (cx + r * 0.95, cy);
    let x0 = (p0.0.floor().max(0.0)) as usize;
    let x1 = (p2.0.ceil().min(w as f32)) as usize;
    let y0 = (p0.1.floor().max(0.0)) as usize;
    let y1 = (p1.1.ceil().min(h as f32)) as usize;
    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
    if area.abs() < 1e-4 {
        return;
    }
    for y in y0..y1 {
        let fy = y as f32 + 0.5;
        for x in x0..x1 {
            if mask[y * w + x] == 0 {
                continue;
            }
            let fx = x as f32 + 0.5;
            let w0 = ((p1.0 - fx) * (p2.1 - fy) - (p1.1 - fy) * (p2.0 - fx)) / area;
            let w1 = ((p2.0 - fx) * (p0.1 - fy) - (p2.1 - fy) * (p0.0 - fx)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                blend_px(fb, w, x, y, col);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_thick_line(
    fb: &mut [u8],
    w: usize,
    h: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    thick: f32,
    col: [u8; 4],
) {
    let steps = ((x1 - x0).abs().max((y1 - y0).abs())).max(1);
    let r = (thick * 0.5).max(0.8);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let px = x0 as f32 + (x1 - x0) as f32 * t;
        let py = y0 as f32 + (y1 - y0) as f32 * t;
        let rx0 = (px - r).max(0.0) as usize;
        let rx1 = (px + r + 1.0).min(w as f32) as usize;
        let ry0 = (py - r).max(0.0) as usize;
        let ry1 = (py + r + 1.0).min(h as f32) as usize;
        for y in ry0..ry1 {
            for x in rx0..rx1 {
                blend_px(fb, w, x, y, col);
            }
        }
    }
}

fn blit_rgba_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    dx: usize,
    dy: usize,
    src: &[u8],
    sw: usize,
    sh: usize,
) {
    for y in 0..sh {
        let ty = dy + y;
        if ty >= h {
            break;
        }
        for x in 0..sw {
            let tx = dx + x;
            if tx >= w {
                continue;
            }
            let ma = mask[ty * w + tx] as u32;
            if ma == 0 {
                continue;
            }
            let si = (y * sw + x) * 4;
            if si + 3 >= src.len() {
                continue;
            }
            let sa = ((src[si + 3] as u32 * ma) / 255) as u8;
            if sa > 0 {
                blend_px(fb, w, tx, ty, [src[si], src[si + 1], src[si + 2], sa]);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    src: &[u8],
    sw: usize,
    sh: usize,
    cover: bool,
) {
    if sw == 0 || sh == 0 || src.len() < sw * sh * 4 {
        return;
    }
    let scale = if cover {
        (vw as f32 / sw as f32).max(vh as f32 / sh as f32)
    } else {
        (vw as f32 / sw as f32).min(vh as f32 / sh as f32)
    };
    let dw = ((sw as f32 * scale).round() as usize).max(1);
    let dh = ((sh as f32 * scale).round() as usize).max(1);
    let ox = vx as isize + (vw as isize - dw as isize) / 2;
    let oy = vy as isize + (vh as isize - dh as isize) / 2;

    for py in vy..(vy + vh).min(h) {
        let ly = py as isize - oy;
        if ly < 0 || ly >= dh as isize {
            continue;
        }
        let fy = (ly as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5;
        let y0 = (fy.floor().max(0.0) as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);

        for px in vx..(vx + vw).min(w) {
            let ma = mask[py * w + px] as u32;
            if ma == 0 {
                continue;
            }
            let lx = px as isize - ox;
            if lx < 0 || lx >= dw as isize {
                continue;
            }
            let fx = (lx as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5;
            let x0 = (fx.floor().max(0.0) as usize).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;

            let mut out = [0u8; 4];
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - wx) + src[i10 + c] as f32 * wx;
                let bot = src[i01 + c] as f32 * (1.0 - wx) + src[i11 + c] as f32 * wx;
                out[c] = (top * (1.0 - wy) + bot * wy).clamp(0.0, 255.0) as u8;
            }
            out[3] = ((out[3] as u32 * ma) / 255) as u8;
            blend_px(fb, w, px, py, out);
        }
    }
}

/// Fast headless CPU Z-buffered studio-lit 3D/CAD isometric rasterizer for thumbnails.
fn rasterize_model3d_preview(model: &LoadedModel3D, fb: &mut [u8], w: usize, h: usize) -> bool {
    if model.meshes.is_empty() && model.splats.is_empty() {
        return false;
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
    let dir = [sy * cp, sp, cy * cp];
    let cam_dist = 2.65_f32;
    let scale = (w.min(h) as f32) * 0.94;
    let cx = w as f32 * 0.5;
    let cy_scr = h as f32 * 0.50;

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
        let step = (tri_count / 35_000).max(1);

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
            let rim = (1.0 - ndv).powf(2.6) * 0.24;

            let r = ((base[0] * (0.26 + 0.85 * ndl1 + 0.28 * ndl2) + 0.90 * rim).clamp(0.0, 1.0) * 255.0) as u8;
            let g = ((base[1] * (0.27 + 0.84 * ndl1 + 0.30 * ndl2) + 0.94 * rim).clamp(0.0, 1.0) * 255.0) as u8;
            let b = ((base[2] * (0.30 + 0.80 * ndl1 + 0.36 * ndl2) + 0.98 * rim).clamp(0.0, 1.0) * 255.0) as u8;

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

#[allow(clippy::too_many_arguments)]
fn draw_code_lines_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    text: &str,
) {
    let mut y = vy + 10;
    let max_chars = ((vw.saturating_sub(16)) / 6).max(8);
    for (li, line) in text.lines().take(20).enumerate() {
        if y + 9 >= vy + vh {
            break;
        }
        let col = if line.trim_start().starts_with("//") || line.trim_start().starts_with('#') {
            TEXT_MUTED
        } else if li % 4 == 0 {
            ACCENT_LIME
        } else {
            TEXT_LIGHT
        };
        let snippet: String = line.chars().take(max_chars).collect();
        draw_text_5x7_masked(fb, mask, w, h, vx + 8, y, &snippet, col, 1);
        y += 10;
    }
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

#[allow(clippy::too_many_arguments)]
fn draw_text_5x7_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    col: [u8; 4],
    scale: usize,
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
                            if tx < w && ty < h && mask[ty * w + tx] > 128 {
                                blend_px(fb, w, tx, ty, col);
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

#[allow(clippy::too_many_arguments)]
fn draw_text_5x7_unclipped(
    fb: &mut [u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    col: [u8; 4],
    scale: usize,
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
                            if tx < w && ty < h {
                                blend_px(fb, w, tx, ty, col);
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
        '>' => [0x10, 0x08, 0x04, 0x02, 0x04, 0x08, 0x10],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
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

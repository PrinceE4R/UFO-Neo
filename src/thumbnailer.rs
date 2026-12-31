#![allow(dead_code)]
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

use crate::detector::{detect_format, DataKind, FileFormat, Model3DKind, OfficeKind};
use crate::viewers::image_decode::decode_image_file;
use crate::viewers::model3d_decode::{
    decode_model3d_file, mat4_mul, mat4_mul_point, trs_to_mat4, LoadedModel3D, PrimitiveMode3D,
    MAT4_ID,
};
use crate::viewers::office_convert::try_read_cached_office_pdf;
use crate::viewers::pdf_viewer::LoadedPdf;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::Path;

const MAX_READ_BYTES: u64 = 32 * 1024 * 1024; // 32 MB safety cap for fast, low-RAM Explorer thumbnailing
const MAX_PDF_THUMB_BYTES: usize = 20 * 1024 * 1024;
const MAX_SVG_THUMB_BYTES: usize = 4 * 1024 * 1024;
const MAX_RASTER_DIM: u32 = 12_000;
const MAX_RASTER_PIXELS: u64 = 36_000_000; // 36 MP safety cap against decompression bombs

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
        let out = encode_premul_bgra(dim, &rgba);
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

fn encode_premul_bgra(dim: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + (dim * dim * 4) as usize);
    out.extend_from_slice(&dim.to_le_bytes());
    out.extend_from_slice(&dim.to_le_bytes());
    // Premultiplied BGRA for Win32 CreateDIBSection / WTSAT_ARGB
    for px in rgba.chunks_exact(4) {
        let a = px[3] as u32;
        out.push(((px[2] as u32 * a + 127) / 255) as u8);
        out.push(((px[1] as u32 * a + 127) / 255) as u8);
        out.push(((px[0] as u32 * a + 127) / 255) as u8);
        out.push(px[3]);
    }
    out
}

/// Deterministic FNV-1a 64-bit content hash (file_size_u64_le + head_64kb + tail_64kb).
/// Matches `native/ufo_thumb_provider.cpp` bit-for-bit across both disk files and COM `IStream`.
pub fn compute_content_thumb_hash(path: &Path) -> Option<String> {
    use std::io::{Seek, SeekFrom};
    const CHUNK: u64 = 65_536;
    let mut f = std::fs::File::open(path).ok()?;
    let file_len = f.metadata().ok()?.len();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let prime: u64 = 0x0000_0100_0000_01b3;
    let mut mix = |buf: &[u8]| {
        for &b in buf {
            h ^= b as u64;
            h = h.wrapping_mul(prime);
        }
    };
    mix(&file_len.to_le_bytes());
    let mut buf = vec![0u8; CHUNK as usize];
    let head_want = file_len.min(CHUNK) as usize;
    if head_want > 0 {
        let mut got = 0usize;
        while got < head_want {
            let n = f.read(&mut buf[got..head_want]).ok()?;
            if n == 0 {
                break;
            }
            got += n;
        }
        mix(&buf[..got]);
    }
    if file_len > CHUNK {
        let tail_off = file_len - CHUNK;
        f.seek(SeekFrom::Start(tail_off)).ok()?;
        let mut got = 0usize;
        while got < CHUNK as usize {
            let n = f.read(&mut buf[got..CHUNK as usize]).ok()?;
            if n == 0 {
                break;
            }
            got += n;
        }
        mix(&buf[..got]);
    }
    Some(format!("{:016x}", h))
}

fn shared_thumb_cache_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStringExt;

        #[repr(C)]
        struct Guid {
            data1: u32,
            data2: u16,
            data3: u16,
            data4: [u8; 8],
        }
        // FOLDERID_LocalAppDataLow (readable by both Medium-integrity app & Low-integrity dllhost.exe)
        const FOLDERID_LOCAL_APP_DATA_LOW: Guid = Guid {
            data1: 0xA520_A1A4,
            data2: 0x1780,
            data3: 0x4FF6,
            data4: [0xBD, 0x18, 0x16, 0x73, 0x43, 0xC5, 0xAF, 0x16],
        };
        #[link(name = "shell32")]
        extern "system" {
            fn SHGetKnownFolderPath(
                rfid: *const Guid,
                dw_flags: u32,
                h_token: *mut c_void,
                ppsz_path: *mut *mut u16,
            ) -> i32;
        }
        #[link(name = "ole32")]
        extern "system" {
            fn CoTaskMemFree(pv: *mut c_void);
        }
        unsafe {
            let mut ptr: *mut u16 = std::ptr::null_mut();
            if SHGetKnownFolderPath(&FOLDERID_LOCAL_APP_DATA_LOW, 0, std::ptr::null_mut(), &mut ptr) >= 0
                && !ptr.is_null()
            {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let os = std::ffi::OsString::from_wide(std::slice::from_raw_parts(ptr, len));
                CoTaskMemFree(ptr as *mut c_void);
                return Some(std::path::PathBuf::from(os).join("UFO-Neo").join("thumbs"));
            }
        }
        std::env::var_os("USERPROFILE")
            .map(|u| std::path::PathBuf::from(u).join("AppData").join("LocalLow").join("UFO-Neo").join("thumbs"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join("Library/Caches/ufo-neo/thumbs"))
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(".cache/ufo-neo/thumbs"))
    }
}

/// Persist the exact right-panel preview bitmap so Windows Explorer (`ufo_thumb_*.dll`) displays it verbatim.
pub fn save_shared_preview_cache(path: &Path, dim: u32, rgba: &[u8]) {
    if rgba.len() != (dim as usize) * (dim as usize) * 4 {
        return;
    }
    let Some(hash) = compute_content_thumb_hash(path) else {
        return;
    };
    let Some(dir) = shared_thumb_cache_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let final_path = dir.join(format!("{}.bgra", hash));
    let tmp_path = dir.join(format!("{}.{}.tmp", hash, std::process::id()));
    let encoded = encode_premul_bgra(dim, rgba);
    if std::fs::write(&tmp_path, &encoded).is_ok() {
        let _ = std::fs::rename(&tmp_path, &final_path);
    } else {
        let _ = std::fs::remove_file(&tmp_path);
    }
    // Keep cache bounded (<= 256 files, ~64 MB max)
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut entries: Vec<(std::time::SystemTime, std::path::PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("bgra") {
                    let mtime = e.metadata().ok()?.modified().ok()?;
                    Some((mtime, p))
                } else {
                    None
                }
            })
            .collect();
        if entries.len() > 256 {
            entries.sort_by_key(|(t, _)| *t);
            for (_, p) in entries.into_iter().take(32) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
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

/// Render a clean, frameless `dim x dim` thumbnail for `input` (synced with Windows Explorer DLLs).
pub fn render_file_thumbnail_card(input: &Path, dim: u32) -> Result<Vec<u8>, String> {
    let w = dim as usize;
    let h = dim as usize;
    let mut fb = vec![0u8; w * h * 4];
    let full_mask = vec![255u8; w * h];

    // Read file bytes safely (cap for massive videos/archives so UI & file managers never stall)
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

    match format {
        FileFormat::Image { kind, .. } => {
            let safe_to_decode = if file_len > MAX_READ_BYTES {
                false
            } else if kind.is_vector() {
                bytes.len() <= MAX_SVG_THUMB_BYTES
            } else if let Ok((iw, ih)) = image::image_dimensions(input) {
                iw > 0
                    && ih > 0
                    && iw <= MAX_RASTER_DIM
                    && ih <= MAX_RASTER_DIM
                    && (iw as u64) * (ih as u64) <= MAX_RASTER_PIXELS
            } else {
                true
            };
            if safe_to_decode {
                if let Ok(img) = decode_image_file(input, &bytes, kind) {
                    if img.width > 0 && img.height > 0 {
                        if let Some(src) = img.current_rgba(0) {
                            if kind.is_vector() {
                                let pad = (w / 32).max(2);
                                blit_masked(
                                    &mut fb,
                                    &full_mask,
                                    w,
                                    h,
                                    pad,
                                    pad,
                                    w.saturating_sub(pad * 2),
                                    h.saturating_sub(pad * 2),
                                    src,
                                    img.width as usize,
                                    img.height as usize,
                                    false,
                                );
                            } else {
                                render_frameless_image_with_play(
                                    &mut fb,
                                    w,
                                    h,
                                    src,
                                    img.width as usize,
                                    img.height as usize,
                                    false,
                                );
                            }
                            return Ok(fb);
                        }
                    }
                }
            }
            draw_clean_generic_page(&mut fb, w, h, &ext_badge);
        }
        FileFormat::Model3D { kind, .. } => {
            let pad = (w / 32).max(2);
            let vw = w.saturating_sub(pad * 2).max(16);
            let vh = h.saturating_sub(pad * 2).max(16);
            if let Ok(model) = decode_model3d_file(input, &bytes, kind) {
                let mut m_fb = vec![0u8; vw * vh * 4];
                if rasterize_model3d_preview(&model, &mut m_fb, vw, vh) {
                    blit_rgba_masked(&mut fb, &full_mask, w, h, pad, pad, &m_fb, vw, vh);
                    return Ok(fb);
                }
            }
            draw_clean_generic_page(&mut fb, w, h, &ext_badge);
        }
        FileFormat::Pdf => {
            if !bytes.is_empty() && bytes.len() <= MAX_PDF_THUMB_BYTES {
                if let Ok(mut doc) = LoadedPdf::from_bytes(bytes.clone()) {
                    doc.rasterize_page(0, 0.75);
                    if doc.cached_width > 0 && doc.cached_height > 0 && !doc.raw_page_rgba.is_empty() {
                        draw_clean_white_media_page(
                            &mut fb,
                            w,
                            h,
                            &doc.raw_page_rgba,
                            doc.cached_width as usize,
                            doc.cached_height as usize,
                        );
                        return Ok(fb);
                    }
                }
            }
            draw_clean_generic_page(&mut fb, w, h, &ext_badge);
        }
        FileFormat::Video { .. } => {
            if let Some((fw, fh, frame_rgba)) = try_grab_video_frame(input) {
                render_frameless_image_with_play(&mut fb, w, h, &frame_rgba, fw, fh, true);
                return Ok(fb);
            }
            draw_clean_video_fallback(&mut fb, w, h);
        }
        FileFormat::Audio { .. } => {
            draw_clean_cd_disc(&mut fb, w, h);
        }
        FileFormat::Font { .. } => {
            if !draw_real_font_card(&mut fb, w, h, &bytes, &ext_badge) {
                draw_clean_font_card(&mut fb, w, h);
            }
        }
        FileFormat::Office { kind, .. } => {
            let pad = (w / 28).max(3);
            let vw = w.saturating_sub(pad * 2).max(16);
            let vh = h.saturating_sub(pad * 2).max(16);
            let ok = if matches!(
                kind,
                OfficeKind::WordDoc
                    | OfficeKind::OdtDoc
                    | OfficeKind::PowerPoint
                    | OfficeKind::OdpPresentation
                    | OfficeKind::Keynote
            ) {
                try_render_office_thumbnail(input, &bytes, kind, &mut fb, &full_mask, w, h, pad, pad, vw, vh)
            } else {
                false
            };
            if !ok {
                draw_clean_generic_page(&mut fb, w, h, &ext_badge);
            }
        }
        FileFormat::Data {
            kind: DataKind::Spreadsheet,
            ..
        } => {
            let pad = (w / 32).max(2);
            let vw = w.saturating_sub(pad * 2).max(16);
            let vh = h.saturating_sub(pad * 2).max(16);
            if !try_render_spreadsheet_thumbnail(
                input,
                &bytes,
                &ext_lower,
                &mut fb,
                &full_mask,
                w,
                h,
                pad,
                pad,
                vw,
                vh,
            ) {
                let empty_grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
                draw_spreadsheet_corner_masked(&mut fb, &full_mask, w, h, pad, pad, vw, vh, &empty_grid);
            }
        }
        FileFormat::Text { .. } => {
            let slice = &bytes[..bytes.len().min(4096)];
            let text = if slice.starts_with(&[0xFF, 0xFE]) {
                let units: Vec<u16> = slice[2..]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            } else if slice.starts_with(&[0xFE, 0xFF]) {
                let units: Vec<u16> = slice[2..]
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            } else {
                String::from_utf8_lossy(slice.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(slice))
                    .into_owned()
            };
            draw_clean_text_page(&mut fb, w, h, &text, &ext_badge);
        }
        FileFormat::ArchiveSecurity { .. } => {
            draw_clean_archive_folder(&mut fb, w, h, &ext_badge);
        }
        FileFormat::Binary { .. } | FileFormat::System { .. } => {
            draw_clean_binary_card(&mut fb, w, h, &bytes, &ext_badge);
        }
        _ => {
            draw_clean_generic_page(&mut fb, w, h, &ext_badge);
        }
    }

    Ok(fb)
}

fn render_frameless_image_with_play(
    fb: &mut [u8],
    w: usize,
    h: usize,
    src: &[u8],
    sw: usize,
    sh: usize,
    with_play: bool,
) {
    if sw == 0 || sh == 0 || src.len() < sw * sh * 4 {
        return;
    }
    let pad = (w as f32 * 0.03).max(2.0);
    let max_w = (w as f32 - pad * 2.0).max(8.0);
    let max_h = (h as f32 - pad * 2.0).max(8.0);
    let scale = (max_w / sw as f32).min(max_h / sh as f32);
    let dw = ((sw as f32 * scale).round() as usize).clamp(4, w);
    let dh = ((sh as f32 * scale).round() as usize).clamp(4, h);
    let ox = (w - dw) / 2;
    let oy = (h - dh) / 2;
    let rad = (dw.min(dh) as f32 * 0.045).clamp(2.0, 10.0);

    let mut mask = vec![0u8; w * h];
    let cx = ox as f32 + dw as f32 * 0.5;
    let cy = oy as f32 + dh as f32 * 0.5;
    let bx = dw as f32 * 0.5;
    let by = dh as f32 * 0.5;
    for y in oy..(oy + dh).min(h) {
        let py = y as f32 + 0.5 - cy;
        for x in ox..(ox + dw).min(w) {
            let px = x as f32 + 0.5 - cx;
            let a = clamp01(0.5 - sd_rounded_box(px, py, bx, by, rad));
            mask[y * w + x] = (a * 255.0) as u8;
        }
    }

    blit_masked(fb, &mask, w, h, ox, oy, dw, dh, src, sw, sh, false);

    if with_play {
        let r = (dw.min(dh) as f32 * 0.19).clamp(12.0, 42.0);
        draw_circle_masked(fb, &mask, w, h, cx, cy, r, [0x0F, 0x17, 0x2A, 165]);
        draw_circle_ring_masked(fb, &mask, w, h, cx, cy, r, 1.8, [0xFF, 0xFF, 0xFF, 220]);
        let tr = r * 0.45;
        draw_play_triangle_masked(fb, &mask, w, h, cx + tr * 0.16, cy, tr, [0xFF, 0xFF, 0xFF, 245]);
    }
}

fn draw_clean_white_media_page(fb: &mut [u8], w: usize, h: usize, src: &[u8], sw: usize, sh: usize) {
    if sw == 0 || sh == 0 {
        return;
    }
    let pad = (w as f32 * 0.04).max(3.0);
    let max_w = (w as f32 - pad * 2.0).max(12.0);
    let max_h = (h as f32 - pad * 2.0).max(12.0);
    let scale = (max_w / sw as f32).min(max_h / sh as f32);
    let dw = ((sw as f32 * scale).round() as usize).clamp(12, w);
    let dh = ((sh as f32 * scale).round() as usize).clamp(12, h);
    let ox = (w - dw) / 2;
    let oy = (h - dh) / 2;
    let rad = (dw.min(dh) as f32 * 0.03).clamp(2.0, 7.0);
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, dw, dh, rad, [0xFF, 0xFF, 0xFF, 255], [0xD4, 0xDA, 0xE3, 255]);
    blit_masked(fb, &mask, w, h, ox, oy, dw, dh, src, sw, sh, false);
}

#[allow(clippy::too_many_arguments)]
fn fill_clean_card_rect(
    fb: &mut [u8],
    w: usize,
    h: usize,
    ox: usize,
    oy: usize,
    dw: usize,
    dh: usize,
    rad: f32,
    fill: [u8; 4],
    border: [u8; 4],
) -> Vec<u8> {
    let mut mask = vec![0u8; w * h];
    let cx = ox as f32 + dw as f32 * 0.5;
    let cy = oy as f32 + dh as f32 * 0.5;
    let bx = dw as f32 * 0.5;
    let by = dh as f32 * 0.5;
    let y0 = oy.saturating_sub(2);
    let y1 = (oy + dh + 2).min(h);
    let x0 = ox.saturating_sub(2);
    let x1 = (ox + dw + 2).min(w);
    for y in y0..y1 {
        let py = y as f32 + 0.5 - cy;
        for x in x0..x1 {
            let px = x as f32 + 0.5 - cx;
            let d = sd_rounded_box(px, py, bx, by, rad);
            let fill_a = clamp01(0.5 - d);
            if fill_a > 0.0 {
                mask[y * w + x] = (clamp01(0.5 - (d + 1.0)) * 255.0) as u8;
                blend_px(fb, w, x, y, [fill[0], fill[1], fill[2], ((fill[3] as f32) * fill_a) as u8]);
            }
            let edge_a = clamp01(1.1 - (d + 0.5).abs());
            if edge_a > 0.0 {
                blend_px(fb, w, x, y, [border[0], border[1], border[2], ((border[3] as f32) * edge_a) as u8]);
            }
        }
    }
    mask
}

fn draw_clean_text_page(fb: &mut [u8], w: usize, h: usize, text: &str, badge: &str) {
    let ph = ((h as f32) * 0.90).round() as usize;
    let pw = ((ph as f32) * 0.78).round().min((w as f32) * 0.88) as usize;
    let ox = (w - pw) / 2;
    let oy = (h - ph) / 2;
    let rad = (pw as f32 * 0.035).clamp(2.0, 8.0);
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, pw, ph, rad, [0xFF, 0xFF, 0xFF, 255], [0xD4, 0xDA, 0xE3, 255]);

    if text.trim().is_empty() {
        draw_centered_muted_label(fb, &mask, w, h, ox, oy, pw, ph, badge);
        return;
    }

    let pad_x = (pw / 12).max(8);
    let pad_y = (ph / 14).max(8);
    let mut y = oy + pad_y;
    let max_y = oy + ph.saturating_sub(pad_y);
    let max_c = (pw.saturating_sub(pad_x * 2) / 6).max(6);

    for (li, raw_line) in text.lines().take(26).enumerate() {
        if y + 8 > max_y {
            break;
        }
        let trimmed = raw_line.trim_start();
        let col = if trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with("--") {
            [0x64, 0x74, 0x8B, 255]
        } else if li == 0 || trimmed.starts_with("fn ") || trimmed.starts_with("def ") || trimmed.starts_with("class ") || trimmed.starts_with("import ") {
            [0x0F, 0x17, 0x2A, 255]
        } else {
            [0x33, 0x41, 0x55, 255]
        };
        let snip: String = raw_line.replace('\t', "  ").chars().take(max_c).collect();
        draw_text_5x7_clipped(fb, &mask, w, h, ox + pad_x, y, ox + pw - pad_x, max_y, &snip, col, 1);
        y += 10;
    }
}

fn draw_clean_cd_disc(fb: &mut [u8], w: usize, h: usize) {
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let max_r = (w.min(h) as f32) * 0.44;
    let hole_r = max_r * 0.16;
    let hub_r = max_r * 0.34;

    for y in 0..h {
        let dy = y as f32 + 0.5 - cy;
        for x in 0..w {
            let dx = x as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let outer_a = clamp01(0.5 - (dist - max_r));
            let hole_a = clamp01(0.5 - (hole_r - dist));
            let a = outer_a * hole_a;
            if a <= 0.0 {
                continue;
            }
            let angle = dy.atan2(dx);
            let sheen = ((angle * 2.0 - 0.8).cos() * 0.5 + 0.5).powf(2.2);
            let spec_r = (angle * 2.0 - 0.4).cos().max(0.0).powf(3.0);
            let spec_g = (angle * 2.0 - 0.9).cos().max(0.0).powf(3.0);
            let spec_b = (angle * 2.0 - 1.4).cos().max(0.0).powf(3.0);

            let (r, g, b, alpha) = if dist < hub_r {
                let hub_edge = (1.0 - ((dist - hub_r).abs() / 2.2).clamp(0.0, 1.0)) * 0.25;
                let base = 212.0 - hub_edge * 60.0;
                (base, base + 4.0, base + 10.0, a * 0.78)
            } else {
                let rad_t = ((dist - hub_r) / (max_r - hub_r)).clamp(0.0, 1.0);
                let groove = (rad_t * 14.0).sin() * 3.5;
                let base = 204.0 + sheen * 36.0 + groove;
                (
                    (base + spec_r * 24.0 - spec_b * 10.0).clamp(0.0, 255.0),
                    (base + spec_g * 22.0 + 3.0).clamp(0.0, 255.0),
                    (base + spec_b * 30.0 + 8.0).clamp(0.0, 255.0),
                    a,
                )
            };
            blend_px(fb, w, x, y, [r as u8, g as u8, b as u8, (alpha * 255.0) as u8]);

            let rim_out = clamp01(1.1 - (dist - max_r + 0.6).abs());
            if rim_out > 0.0 {
                blend_px(fb, w, x, y, [0x94, 0xA3, 0xB8, (rim_out * 210.0) as u8]);
            }
            let rim_in = clamp01(1.0 - (dist - hole_r - 0.5).abs());
            if rim_in > 0.0 {
                blend_px(fb, w, x, y, [0x94, 0xA3, 0xB8, (rim_in * 190.0) as u8]);
            }
        }
    }
}

fn draw_clean_video_fallback(fb: &mut [u8], w: usize, h: usize) {
    let dw = ((w as f32) * 0.90).round() as usize;
    let dh = ((dw as f32) * 9.0 / 16.0).round() as usize;
    let ox = (w - dw) / 2;
    let oy = (h - dh) / 2;
    let rad = (dh as f32 * 0.08).clamp(3.0, 10.0);
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, dw, dh, rad, [0x1E, 0x24, 0x30, 255], [0x33, 0x41, 0x55, 255]);
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let r = (dh as f32 * 0.24).clamp(12.0, 38.0);
    draw_circle_masked(fb, &mask, w, h, cx, cy, r, [0x0F, 0x17, 0x2A, 175]);
    draw_circle_ring_masked(fb, &mask, w, h, cx, cy, r, 1.8, [0xFF, 0xFF, 0xFF, 225]);
    let tr = r * 0.45;
    draw_play_triangle_masked(fb, &mask, w, h, cx + tr * 0.16, cy, tr, [0xFF, 0xFF, 0xFF, 245]);
}

fn draw_real_font_card(fb: &mut [u8], w: usize, h: usize, raw: &[u8], badge: &str) -> bool {
    use skrifa::outline::{DrawSettings, OutlinePen};
    use skrifa::prelude::{LocationRef, Size};
    use skrifa::string::StringId;
    use skrifa::{FontRef, MetadataProvider};

    let sfnt_owned: Vec<u8>;
    let sfnt: &[u8] = if raw.starts_with(b"wOF2") {
        let rc = raw.to_vec();
        let Some(dec) = std::panic::catch_unwind(move || wuff::decompress_woff2(&rc))
            .ok()
            .and_then(|r| r.ok())
            .filter(|b| !b.is_empty() && b.len() <= 32 * 1024 * 1024)
        else {
            return false;
        };
        sfnt_owned = dec;
        &sfnt_owned
    } else if raw.starts_with(b"wOFF") {
        let rc = raw.to_vec();
        let Some(dec) = std::panic::catch_unwind(move || wuff::decompress_woff1(&rc))
            .ok()
            .and_then(|r| r.ok())
            .filter(|b| !b.is_empty() && b.len() <= 32 * 1024 * 1024)
        else {
            return false;
        };
        sfnt_owned = dec;
        &sfnt_owned
    } else if raw.len() >= 4
        && (raw.starts_with(&[0x00, 0x01, 0x00, 0x00])
            || raw.starts_with(b"OTTO")
            || raw.starts_with(b"true")
            || raw.starts_with(b"ttcf"))
    {
        raw
    } else {
        return false;
    };

    let font = match FontRef::from_index(sfnt, 0) {
        Ok(f) => f,
        Err(_) => return false,
    };

    struct SkiaPen<'a> {
        pb: &'a mut resvg::tiny_skia::PathBuilder,
        ox: f32,
        oy: f32,
    }
    impl OutlinePen for SkiaPen<'_> {
        fn move_to(&mut self, x: f32, y: f32) {
            self.pb.move_to(self.ox + x, self.oy - y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.pb.line_to(self.ox + x, self.oy - y);
        }
        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            self.pb.quad_to(self.ox + cx0, self.oy - cy0, self.ox + x, self.oy - y);
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.pb.cubic_to(
                self.ox + cx0,
                self.oy - cy0,
                self.ox + cx1,
                self.oy - cy1,
                self.ox + x,
                self.oy - y,
            );
        }
        fn close(&mut self) {
            self.pb.close();
        }
    }

    let side = ((w.min(h) as f32) * 0.88).round() as usize;
    let ox = (w - side) / 2;
    let oy = (h - side) / 2;
    let rad = (side as f32 * 0.055).clamp(3.0, 10.0);
    let card_mask = fill_clean_card_rect(
        fb, w, h, ox, oy, side, side, rad,
        [0xFF, 0xFF, 0xFF, 255], [0xD4, 0xDA, 0xE3, 255],
    );

    let charmap = font.charmap();
    let outlines = font.outline_glyphs();
    let draw_text_line = |pm: &mut resvg::tiny_skia::PixmapMut,
                          text: &str,
                          px_size: f32,
                          center_x: f32,
                          baseline_y: f32,
                          color: resvg::tiny_skia::Color|
     -> bool {
        let size = Size::new(px_size);
        let loc = LocationRef::default();
        let gmetrics = font.glyph_metrics(size, loc);
        let mut total_w = 0.0f32;
        let mut gids = Vec::with_capacity(text.len());
        for ch in text.chars() {
            if let Some(gid) = charmap.map(ch) {
                let adv = gmetrics.advance_width(gid).unwrap_or(px_size * 0.5);
                total_w += adv;
                gids.push(gid);
            }
        }
        if gids.is_empty() || total_w <= 0.1 {
            return false;
        }
        let max_w = side as f32 * 0.84;
        let eff_size = if total_w > max_w {
            px_size * (max_w / total_w)
        } else {
            px_size
        };
        let eff_scale = Size::new(eff_size);
        let eff_gm = font.glyph_metrics(eff_scale, loc);
        let eff_w: f32 = gids
            .iter()
            .map(|g| eff_gm.advance_width(*g).unwrap_or(eff_size * 0.5))
            .sum();
        let mut pen_x = center_x - eff_w * 0.5;
        let mut pb = resvg::tiny_skia::PathBuilder::new();
        let mut any_outline = false;
        for gid in gids {
            if let Some(og) = outlines.get(gid) {
                let mut pen = SkiaPen {
                    pb: &mut pb,
                    ox: pen_x,
                    oy: baseline_y,
                };
                if og.draw(DrawSettings::unhinted(eff_scale, loc), &mut pen).is_ok() {
                    any_outline = true;
                }
            }
            pen_x += eff_gm.advance_width(gid).unwrap_or(eff_size * 0.5);
        }
        if !any_outline {
            return false;
        }
        if let Some(path) = pb.finish() {
            let mut paint = resvg::tiny_skia::Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            pm.fill_path(
                &path,
                &paint,
                resvg::tiny_skia::FillRule::Winding,
                resvg::tiny_skia::Transform::identity(),
                None,
            );
            return true;
        }
        false
    };

    let mut overlay = match resvg::tiny_skia::Pixmap::new(w as u32, h as u32) {
        Some(p) => p,
        None => return false,
    };
    let cx = w as f32 * 0.5;
    let big_px = side as f32 * 0.48;
    let big_base = oy as f32 + side as f32 * 0.55;
    let mut pm = overlay.as_mut();
    if !draw_text_line(
        &mut pm,
        "Aa",
        big_px,
        cx,
        big_base,
        resvg::tiny_skia::Color::from_rgba8(0x0F, 0x17, 0x2A, 255),
    ) {
        return false;
    }

    let sub_px = (side as f32 * 0.115).max(11.0);
    let _ = draw_text_line(
        &mut pm,
        "ABC 123",
        sub_px,
        cx,
        oy as f32 + side as f32 * 0.76,
        resvg::tiny_skia::Color::from_rgba8(0x47, 0x55, 0x69, 255),
    );

    for i in 0..(w * h) {
        let m = card_mask[i] as u32;
        if m == 0 {
            continue;
        }
        let pi = i * 4;
        let sa = overlay.data()[pi + 3] as u32;
        if sa == 0 {
            continue;
        }
        let eff_a = (sa * m + 127) / 255;
        let inv_a = 255 - eff_a;
        let sr = ((overlay.data()[pi] as u32 * 255 + sa / 2) / sa).min(255);
        let sg = ((overlay.data()[pi + 1] as u32 * 255 + sa / 2) / sa).min(255);
        let sb = ((overlay.data()[pi + 2] as u32 * 255 + sa / 2) / sa).min(255);
        fb[pi] = ((sr * eff_a + fb[pi] as u32 * inv_a + 127) / 255) as u8;
        fb[pi + 1] = ((sg * eff_a + fb[pi + 1] as u32 * inv_a + 127) / 255) as u8;
        fb[pi + 2] = ((sb * eff_a + fb[pi + 2] as u32 * inv_a + 127) / 255) as u8;
    }

    let div_y = oy + (side * 82) / 100;
    fill_rect_masked(fb, &card_mask, w, h, ox + side / 12, div_y, (side * 10) / 12, 1, [0xE2, 0xE8, 0xF0, 255]);
    let fam: String = font
        .localized_strings(StringId::FAMILY_NAME)
        .english_or_first()
        .map(|s| s.to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| badge.to_string());
    let fs = 1usize;
    let max_chars = ((side * 10) / 12) / (6 * fs).max(1);
    let label: String = fam.to_ascii_uppercase().chars().take(max_chars.max(4)).collect();
    let lw = label.len() * 6 * fs;
    draw_text_5x7_masked(
        fb,
        &card_mask,
        w,
        h,
        w.saturating_sub(lw) / 2,
        div_y + ((side.saturating_sub((side * 82) / 100)).saturating_sub(7)) / 2,
        &label,
        [0x64, 0x74, 0x8B, 255],
        fs,
    );
    true
}

fn draw_clean_font_card(fb: &mut [u8], w: usize, h: usize) {
    let side = ((w.min(h) as f32) * 0.86).round() as usize;
    let ox = (w - side) / 2;
    let oy = (h - side) / 2;
    let rad = (side as f32 * 0.055).clamp(3.0, 10.0);
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, side, side, rad, [0xFF, 0xFF, 0xFF, 255], [0xD4, 0xDA, 0xE3, 255]);

    let big_scale = (side / 28).clamp(3, 8);
    let tw = 11 * big_scale;
    let th = 7 * big_scale;
    let tx = w.saturating_sub(tw) / 2;
    let ty = oy + (side.saturating_sub(th)) * 42 / 100;
    draw_text_5x7_case_masked(fb, &mask, w, h, tx, ty, "Aa", [0x0F, 0x17, 0x2A, 255], big_scale);

    let sub = "ABC 123";
    let ss = if side >= 160 { 2 } else { 1 };
    let sw = sub.len() * 6 * ss;
    let sub_y = ty + th + (side / 12).max(8);
    draw_text_5x7_masked(fb, &mask, w, h, w.saturating_sub(sw) / 2, sub_y, sub, [0x64, 0x74, 0x8B, 255], ss);
}

fn draw_clean_archive_folder(fb: &mut [u8], w: usize, h: usize, badge: &str) {
    let dw = ((w as f32) * 0.86).round() as usize;
    let dh = ((h as f32) * 0.68).round() as usize;
    let ox = (w - dw) / 2;
    let oy = (h - dh) / 2 + (h / 20);
    let rad = (dw as f32 * 0.05).clamp(3.0, 9.0);

    let tab_w = (dw as f32 * 0.40).round() as usize;
    let tab_h = (dh as f32 * 0.22).round() as usize;
    let _ = fill_clean_card_rect(fb, w, h, ox, oy.saturating_sub(tab_h / 2), tab_w, tab_h, rad * 0.8, [0xE8, 0xC2, 0x6A, 255], [0xC9, 0xA0, 0x45, 255]);

    let mask = fill_clean_card_rect(fb, w, h, ox, oy, dw, dh, rad, [0xF6, 0xDA, 0x8E, 255], [0xD1, 0xAA, 0x4E, 255]);

    let zip_w = (dw / 14).max(6);
    let zx = ox + (dw - zip_w) / 2;
    fill_rect_masked(fb, &mask, w, h, zx, oy, zip_w, dh, [0xDF, 0xBD, 0x68, 255]);
    let tooth_h = (dh / 18).max(3);
    let mut ty = oy + 4;
    let mut left = true;
    while ty + tooth_h < oy + dh - 4 {
        let tx = if left { zx + 1 } else { zx + zip_w / 2 };
        fill_rect_masked(fb, &mask, w, h, tx, ty, (zip_w / 2).max(2), tooth_h / 2 + 1, [0x6B, 0x56, 0x24, 255]);
        ty += tooth_h;
        left = !left;
    }

    let fs = if w >= 180 { 2 } else { 1 };
    draw_text_5x7_masked(fb, &mask, w, h, ox + (dw / 12).max(8), oy + dh.saturating_sub(7 * fs + 10), badge, [0x5C, 0x48, 0x1B, 255], fs);
}

fn draw_clean_binary_card(fb: &mut [u8], w: usize, h: usize, bytes: &[u8], badge: &str) {
    let dw = ((w as f32) * 0.86).round() as usize;
    let dh = ((h as f32) * 0.78).round() as usize;
    let ox = (w - dw) / 2;
    let oy = (h - dh) / 2;
    let rad = (dw as f32 * 0.05).clamp(3.0, 9.0);
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, dw, dh, rad, [0xF8, 0xFA, 0xFC, 255], [0xCB, 0xD5, 0xE1, 255]);

    let bar_h = (dh / 6).max(12);
    fill_rect_masked(fb, &mask, w, h, ox, oy, dw, bar_h, [0xE2, 0xE8, 0xF0, 255]);
    draw_hline_masked(fb, &mask, w, h, ox, ox + dw, oy + bar_h, [0xCB, 0xD5, 0xE1, 255]);
    draw_text_5x7_masked(fb, &mask, w, h, ox + 10, oy + bar_h.saturating_sub(7) / 2, badge, [0x33, 0x41, 0x55, 255], 1);

    let mut y = oy + bar_h + 8;
    let step = ((dh - bar_h) / 8).max(10);
    for row in 0..7 {
        if y + 8 >= oy + dh - 4 {
            break;
        }
        let mut line = format!("{:04X}:", row * 4);
        for bi in 0..4 {
            if let Some(&b) = bytes.get(row * 4 + bi) {
                line.push_str(&format!(" {:02X}", b));
            } else {
                line.push_str(" --");
            }
        }
        let col = if row == 0 { [0x0F, 0x17, 0x2A, 255] } else { [0x64, 0x74, 0x8B, 255] };
        draw_text_5x7_clipped(fb, &mask, w, h, ox + 10, y, ox + dw - 6, oy + dh - 4, &line, col, 1);
        y += step;
    }
}

fn draw_clean_generic_page(fb: &mut [u8], w: usize, h: usize, badge: &str) {
    let ph = ((h as f32) * 0.88).round() as usize;
    let pw = ((ph as f32) * 0.78).round().min((w as f32) * 0.84) as usize;
    let ox = (w - pw) / 2;
    let oy = (h - ph) / 2;
    let rad = (pw as f32 * 0.04).clamp(2.0, 8.0);
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, pw, ph, rad, [0xFF, 0xFF, 0xFF, 255], [0xD4, 0xDA, 0xE3, 255]);
    draw_centered_muted_label(fb, &mask, w, h, ox, oy, pw, ph, badge);
}

#[allow(clippy::too_many_arguments)]
fn draw_centered_muted_label(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    ox: usize,
    oy: usize,
    pw: usize,
    ph: usize,
    label: &str,
) {
    let fs = if pw >= 140 && label.len() <= 4 { 3 } else if pw >= 90 { 2 } else { 1 };
    let tw = label.len() * 6 * fs;
    let th = 7 * fs;
    let tx = ox + pw.saturating_sub(tw) / 2;
    let ty = oy + ph.saturating_sub(th) / 2;
    draw_text_5x7_masked(fb, mask, w, h, tx, ty, label, [0x47, 0x55, 0x69, 255], fs);
}

#[allow(clippy::too_many_arguments)]
fn draw_text_5x7_case_masked(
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
        let g = if ch == 'a' {
            [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F]
        } else {
            glyph_5x7(ch.to_ascii_uppercase())
        };
        for (row, &bits) in g.iter().enumerate() {
            for ci in 0..5 {
                if (bits & (1 << (4 - ci))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let tx = cx + ci * scale + sx;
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
    }
}

#[derive(Debug, Clone, Copy)]
struct AdaptiveCardRect {
    cy: f32,
    bx: f32,
    by: f32,
    r: f32,
}

/// Resize the rounded-card silhouette proportionally to an image's aspect ratio,
/// clamped so extreme strips/columns still stay legible with room for the outline & pill.
fn compute_adaptive_image_card(img_w: u32, img_h: u32) -> AdaptiveCardRect {
    let ratio = (img_w as f32 / img_h.max(1) as f32).clamp(0.05, 20.0);
    let max_bx = 0.45_f32;
    let max_by = 0.42_f32;
    let min_bx = 0.19_f32;
    let min_by = 0.11_f32;

    let (mut bx, mut by) = if ratio >= max_bx / max_by {
        (max_bx, max_bx / ratio)
    } else {
        (max_by * ratio, max_by)
    };
    bx = bx.clamp(min_bx, max_bx);
    by = by.clamp(min_by, max_by);

    let cy = if by > 0.36 { 0.465 } else { 0.49 };
    let r = (bx.min(by) * 0.22).clamp(0.032, 0.068);
    AdaptiveCardRect { cy, bx, by, r }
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
        ThumbStyle::OfficeLandscape => (0.08, 0.285, 0.92, 0.81),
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
            if !rendered_live {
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
            if !rendered_live {
                // Clean slide / sheet skeleton blocks below top lime header
                let y0 = (df * 0.34) as usize;
                draw_placeholder_lines(fb, mask, w, h, vx + 10, y0, vw.saturating_sub(20), 4);
            }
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

fn draw_extension_badge(
    fb: &mut [u8],
    w: usize,
    h: usize,
    style: ThumbStyle,
    ext: &str,
    adaptive_card: Option<AdaptiveCardRect>,
) {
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

    let (bx, by, bw, bh, radius) = if let Some(card) = adaptive_card {
        let pad_x = df * 0.085;
        let bw = (text_w as f32 + pad_x * 2.0).clamp(df * 0.34, df * 0.74);
        let bh = (text_h as f32 + df * 0.075).clamp(df * 0.15, df * 0.22);
        let bh_norm = bh / df;
        let card_bot = card.cy + card.by;
        // On thin landscape banners, shift the pill slightly below the edge so the banner stays legible.
        let pill_cy_norm = if card.by < 0.26 {
            let t = ((0.26 - card.by) / 0.15).clamp(0.0, 1.0);
            card_bot + bh_norm * (0.12 + 0.44 * t)
        } else {
            card_bot
        };
        let clamped_cy = pill_cy_norm.min(1.0 - bh_norm * 0.5 - 0.015);
        (df * 0.5, df * clamped_cy, bw, bh, bh * 0.5)
    } else {
        match style {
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
            // Top full-width lime header bar (14 Office/Slides) — kept clear of live content viewport
            ThumbStyle::OfficeLandscape => {
                let bw = df * 0.84;
                let bh = (text_h as f32 + df * 0.04).clamp(df * 0.115, df * 0.155);
                (df * 0.5, df * 0.205, bw, bh, bh * 0.45)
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

    // Compute exact world-space bounds after node transforms so GLBs with root TRS offsets never render blank!
    let mut wmin = [f32::INFINITY; 3];
    let mut wmax = [f32::NEG_INFINITY; 3];
    let mut has_wbounds = false;
    for mesh in &model.meshes {
        if mesh.positions.is_empty() {
            continue;
        }
        let world_m = mesh
            .node_idx
            .and_then(|ni| node_worlds.get(ni).copied())
            .unwrap_or(MAT4_ID);
        let vstep = (mesh.positions.len() / 512).max(1);
        for vi in (0..mesh.positions.len()).step_by(vstep) {
            let wp = if mesh.node_idx.is_some() {
                mat4_mul_point(&world_m, mesh.positions[vi])
            } else {
                mesh.positions[vi]
            };
            if wp[0].is_finite() && wp[1].is_finite() && wp[2].is_finite() {
                for a in 0..3 {
                    wmin[a] = wmin[a].min(wp[a]);
                    wmax[a] = wmax[a].max(wp[a]);
                }
                has_wbounds = true;
            }
        }
    }
    let (center, radius) = if has_wbounds {
        let c = [
            (wmin[0] + wmax[0]) * 0.5,
            (wmin[1] + wmax[1]) * 0.5,
            (wmin[2] + wmax[2]) * 0.5,
        ];
        let ext = [
            (wmax[0] - wmin[0]) * 0.5,
            (wmax[1] - wmin[1]) * 0.5,
            (wmax[2] - wmin[2]) * 0.5,
        ];
        let r = (ext[0] * ext[0] + ext[1] * ext[1] + ext[2] * ext[2]).sqrt();
        if r > 1e-6 { (c, r) } else { (model.center, model.radius) }
    } else {
        (model.center, model.radius)
    };
    let inv_r = 1.0 / radius.max(1e-5);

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

    if !drew_any {
        // Fallback for line-only CAD formats (DXF, G-Code, wireframe-only IGES/STEP)
        for mesh in &model.meshes {
            if mesh.primitive_mode != PrimitiveMode3D::Lines || mesh.indices.len() < 2 {
                continue;
            }
            let world_m = mesh
                .node_idx
                .and_then(|ni| node_worlds.get(ni).copied())
                .unwrap_or(MAT4_ID);
            let seg_count = mesh.indices.len() / 2;
            let step = (seg_count / 25_000).max(1);
            for si in (0..seg_count).step_by(step) {
                let i0 = mesh.indices[si * 2] as usize;
                let i1 = mesh.indices[si * 2 + 1] as usize;
                if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() {
                    continue;
                }
                let p0 = if mesh.node_idx.is_some() { mat4_mul_point(&world_m, mesh.positions[i0]) } else { mesh.positions[i0] };
                let p1 = if mesh.node_idx.is_some() { mat4_mul_point(&world_m, mesh.positions[i1]) } else { mesh.positions[i1] };
                let (Some(s0), Some(s1)) = (project(p0), project(p1)) else {
                    continue;
                };
                let dx = s1.0 - s0.0;
                let dy = s1.1 - s0.1;
                let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, 512.0) as usize;
                for k in 0..=steps {
                    let t = k as f32 / steps as f32;
                    let px = (s0.0 + dx * t).round() as isize;
                    let py = (s0.1 + dy * t).round() as isize;
                    if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                        let z = s0.2 + (s1.2 - s0.2) * t;
                        let idx = py as usize * w + px as usize;
                        if z < zbuf[idx] {
                            zbuf[idx] = z;
                            let pi = idx * 4;
                            fb[pi] = 0xC8;
                            fb[pi + 1] = 0xE2;
                            fb[pi + 2] = 0xF8;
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
        ',' => [0x00, 0x00, 0x00, 0x00, 0x0C, 0x04, 0x08],
        ';' => [0x00, 0x0C, 0x00, 0x00, 0x0C, 0x04, 0x08],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        '"' => [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '$' => [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        '@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        '*' => [0x00, 0x04, 0x15, 0x0E, 0x15, 0x04, 0x00],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '\\' => [0x10, 0x08, 0x08, 0x04, 0x02, 0x02, 0x01],
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x00, 0x0E, 0x01, 0x06, 0x04, 0x00, 0x04],
    }
}

// =========================================================================
// OFFICE (DOCS / POWERPOINT) & SPREADSHEET LIVE THUMBNAIL RENDERERS
// =========================================================================

const MAX_EMBEDDED_THUMB_BYTES: u64 = 4 * 1024 * 1024;
const SHEET_PREVIEW_ROWS: usize = 5;
const SHEET_PREVIEW_COLS: usize = 3;

#[derive(Clone, Default)]
struct ThumbCell {
    text: String,
    bg: Option<[u8; 3]>,
    is_num: bool,
}

#[allow(clippy::too_many_arguments)]
fn draw_text_5x7_clipped(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    clip_x1: usize,
    clip_y1: usize,
    text: &str,
    col: [u8; 4],
    scale: usize,
) {
    let max_x = clip_x1.min(w);
    let max_y = clip_y1.min(h);
    let mut cx = x0;
    for ch in text.chars() {
        if cx + 5 * scale > max_x {
            break;
        }
        let glyph = glyph_5x7(ch.to_ascii_uppercase());
        for (row, &bits) in glyph.iter().enumerate() {
            let py0 = y0 + row * scale;
            if py0 >= max_y {
                break;
            }
            for col_i in 0..5 {
                if (bits & (1 << (4 - col_i))) != 0 {
                    for sy in 0..scale {
                        let ty = py0 + sy;
                        if ty >= max_y {
                            break;
                        }
                        for sx in 0..scale {
                            let tx = cx + col_i * scale + sx;
                            if tx < max_x && mask[ty * w + tx] > 128 {
                                blend_px(fb, w, tx, ty, col);
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_top_width_fit_masked(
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
) {
    if sw == 0 || sh == 0 || src.len() < sw * sh * 4 {
        return;
    }
    let scale = vw as f32 / sw as f32;
    let dw = vw.max(1);
    let dh = ((sh as f32 * scale).round() as usize).max(1);
    let ox = vx as isize + (vw as isize - dw as isize) / 2;
    let oy = vy as isize;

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

#[allow(clippy::too_many_arguments)]
fn blit_office_raster(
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
    is_portrait_doc: bool,
) {
    let pad = (vw / 44).max(2);
    let ix = vx + pad;
    let iy = vy + pad / 2;
    let iw = vw.saturating_sub(pad * 2).max(16);
    let ih = vh.saturating_sub(pad).max(16);

    if is_portrait_doc && (sh as f32) > (sw as f32 * 1.12) {
        // Show upper portion of portrait page 1 at large, legible scale instead of a narrow strip.
        let sheet_w = ((iw as f32 * 0.92) as usize).max(16);
        let sheet_x = ix + (iw - sheet_w) / 2;
        fill_rect_masked(fb, mask, w, h, sheet_x, iy, sheet_w, ih, [0xFF, 0xFF, 0xFF, 255]);
        blit_top_width_fit_masked(fb, mask, w, h, sheet_x, iy, sheet_w, ih, src, sw, sh);
        draw_rect_border_masked(fb, mask, w, h, sheet_x, iy, sheet_w, ih, [0xC7, 0xD0, 0xDC, 255]);
    } else {
        // Full Slide 1 (or landscape doc page) fitted cleanly inside a subtle paper/slide frame.
        let scale = (iw as f32 / sw as f32).min(ih as f32 / sh as f32);
        let dw = ((sw as f32 * scale).round() as usize).max(1).min(iw);
        let dh = ((sh as f32 * scale).round() as usize).max(1).min(ih);
        let ox = ix + (iw - dw) / 2;
        let oy = iy + (ih - dh) / 2;
        fill_rect_masked(fb, mask, w, h, ox, oy, dw, dh, [0xFF, 0xFF, 0xFF, 255]);
        blit_masked(fb, mask, w, h, ox, oy, dw, dh, src, sw, sh, false);
        draw_rect_border_masked(fb, mask, w, h, ox, oy, dw, dh, [0xC7, 0xD0, 0xDC, 255]);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rect_border_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    rw: usize,
    rh: usize,
    col: [u8; 4],
) {
    if rw == 0 || rh == 0 {
        return;
    }
    let x1 = x + rw - 1;
    let y1 = y + rh - 1;
    draw_hline_masked(fb, mask, w, h, x, x + rw, y, col);
    draw_hline_masked(fb, mask, w, h, x, x + rw, y1, col);
    draw_vline_masked(fb, mask, w, h, x, y, y + rh, col);
    draw_vline_masked(fb, mask, w, h, x1, y, y + rh, col);
}

fn try_render_pdf_bytes(
    pdf_bytes: Vec<u8>,
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    is_portrait_doc: bool,
) -> bool {
    if pdf_bytes.is_empty() || pdf_bytes.len() > MAX_PDF_THUMB_BYTES {
        return false;
    }
    let Ok(mut doc) = LoadedPdf::from_bytes(pdf_bytes) else {
        return false;
    };
    doc.rasterize_page(0, 0.75);
    if doc.cached_width == 0 || doc.cached_height == 0 || doc.raw_page_rgba.is_empty() {
        return false;
    }
    blit_office_raster(
        fb,
        mask,
        w,
        h,
        vx,
        vy,
        vw,
        vh,
        &doc.raw_page_rgba,
        doc.cached_width as usize,
        doc.cached_height as usize,
        is_portrait_doc,
    );
    true
}

fn try_render_embedded_zip_thumb(
    bytes: &[u8],
    candidates: &[&str],
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    is_portrait_doc: bool,
) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    let mut matched_idx = None;
    for cand in candidates {
        for i in 0..zip.len() {
            if let Ok(entry) = zip.by_index(i) {
                if entry.name().eq_ignore_ascii_case(cand) {
                    matched_idx = Some((i, entry.name().to_ascii_lowercase()));
                    break;
                }
            }
        }
        if matched_idx.is_some() {
            break;
        }
    }
    let Some((idx, low_name)) = matched_idx else {
        return false;
    };
    let Ok(entry) = zip.by_index(idx) else {
        return false;
    };
    let mut raw = Vec::new();
    if entry.take(MAX_EMBEDDED_THUMB_BYTES).read_to_end(&mut raw).is_err() || raw.is_empty() {
        return false;
    }
    if low_name.ends_with(".pdf") {
        return try_render_pdf_bytes(raw, fb, mask, w, h, vx, vy, vw, vh, is_portrait_doc);
    }
    let Ok(dyn_img) = image::load_from_memory(&raw) else {
        return false;
    };
    let rgba = dyn_img.to_rgba8();
    let (iw, ih) = rgba.dimensions();
    if iw < 32 || ih < 32 {
        return false;
    }
    blit_office_raster(
        fb,
        mask,
        w,
        h,
        vx,
        vy,
        vw,
        vh,
        rgba.as_raw(),
        iw as usize,
        ih as usize,
        is_portrait_doc,
    );
    true
}

#[allow(clippy::too_many_arguments)]
fn try_render_office_thumbnail(
    input: &Path,
    bytes: &[u8],
    kind: OfficeKind,
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) -> bool {
    let is_portrait_doc = matches!(kind, OfficeKind::WordDoc | OfficeKind::OdtDoc);

    // Tier 1: Exact page-1 / slide-1 rasterization if UFO-Neo already cached a PDF conversion
    if let Some(pdf_bytes) = try_read_cached_office_pdf(input) {
        if try_render_pdf_bytes(pdf_bytes, fb, mask, w, h, vx, vy, vw, vh, is_portrait_doc) {
            return true;
        }
    }

    // Tier 2: Embedded package preview generated by Word / PowerPoint / LibreOffice / Keynote
    let is_zip = bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04])
        || bytes.starts_with(&[0x50, 0x4B, 0x05, 0x06]);
    if is_zip {
        let thumb_candidates: &[&str] = match kind {
            OfficeKind::PowerPoint | OfficeKind::WordDoc => &[
                "docProps/thumbnail.jpeg",
                "docProps/thumbnail.jpg",
                "docProps/thumbnail.png",
                "QuickLook/Thumbnail.jpg",
                "QuickLook/Preview.pdf",
                "preview.jpg",
            ],
            OfficeKind::OdpPresentation | OfficeKind::OdtDoc => {
                &["Thumbnails/thumbnail.png", "Thumbnails/thumbnail.jpg"]
            }
            OfficeKind::Keynote => &[
                "preview.jpg",
                "QuickLook/Thumbnail.jpg",
                "QuickLook/Preview.pdf",
            ],
            _ => &[],
        };
        if !thumb_candidates.is_empty()
            && try_render_embedded_zip_thumb(
                bytes,
                thumb_candidates,
                fb,
                mask,
                w,
                h,
                vx,
                vy,
                vw,
                vh,
                is_portrait_doc,
            )
        {
            return true;
        }
    }

    // Tier 3: Fast pure-Rust XML page-1 / slide-1 renderer (works on stripped/generated docs)
    match kind {
        OfficeKind::PowerPoint => render_pptx_slide1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        OfficeKind::OdpPresentation => render_odp_slide1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        OfficeKind::WordDoc => render_docx_page1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        OfficeKind::OdtDoc => render_odt_page1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        _ => false,
    }
}

fn parse_xml_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some([r, g, b])
    } else if s.len() == 8 {
        let r = u8::from_str_radix(&s[2..4], 16).ok()?;
        let g = u8::from_str_radix(&s[4..6], 16).ok()?;
        let b = u8::from_str_radix(&s[6..8], 16).ok()?;
        Some([r, g, b])
    } else {
        None
    }
}

fn rgb_luma(c: [u8; 3]) -> f32 {
    0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32
}

fn wrap_words(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    if max_chars == 0 || max_lines == 0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let wlen = word.chars().count();
        let clen = cur.chars().count();
        if clen == 0 {
            if wlen <= max_chars {
                cur.push_str(word);
            } else {
                cur = word.chars().take(max_chars).collect();
                lines.push(std::mem::take(&mut cur));
                if lines.len() >= max_lines {
                    return lines;
                }
            }
        } else if clen + 1 + wlen <= max_chars {
            cur.push(' ');
            cur.push_str(word);
        } else {
            lines.push(std::mem::take(&mut cur));
            if lines.len() >= max_lines {
                return lines;
            }
            if wlen <= max_chars {
                cur.push_str(word);
            } else {
                cur = word.chars().take(max_chars).collect();
            }
        }
    }
    if !cur.is_empty() && lines.len() < max_lines {
        lines.push(cur);
    }
    lines
}

fn decode_zip_image_rgba(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, path: &str) -> Option<(usize, usize, Vec<u8>)> {
    let entry = zip.by_name(path).ok()?;
    let mut raw = Vec::new();
    entry.take(MAX_EMBEDDED_THUMB_BYTES).read_to_end(&mut raw).ok()?;
    let dyn_img = image::load_from_memory(&raw).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (iw, ih) = rgba.dimensions();
    if iw == 0 || ih == 0 {
        return None;
    }
    Some((iw as usize, ih as usize, rgba.into_raw()))
}

fn parse_rels_image_target(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    rels_path: &str,
    base_dir: &str,
    embed_ids: &[String],
) -> Option<String> {
    let mut xml = String::new();
    zip.by_name(rels_path)
        .ok()?
        .take(256 * 1024)
        .read_to_string(&mut xml)
        .ok()?;
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut fallback_img = None;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Empty(e)) | Ok(quick_xml::events::Event::Start(e)) => {
                if e.local_name().as_ref() == b"Relationship" {
                    let mut id = String::new();
                    let mut target = String::new();
                    let mut rel_type = String::new();
                    for a in e.attributes().flatten() {
                        match a.key.as_ref() {
                            b"Id" => id = String::from_utf8_lossy(&a.value).into_owned(),
                            b"Target" => target = String::from_utf8_lossy(&a.value).into_owned(),
                            b"Type" => rel_type = String::from_utf8_lossy(&a.value).into_owned(),
                            _ => {}
                        }
                    }
                    if rel_type.to_ascii_lowercase().ends_with("/image") {
                        let resolved = resolve_ooxml_rel(base_dir, &target);
                        if embed_ids.is_empty() || embed_ids.iter().any(|eid| eid == &id) {
                            return Some(resolved);
                        }
                        if fallback_img.is_none() {
                            fallback_img = Some(resolved);
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    fallback_img
}

fn resolve_ooxml_rel(base_dir: &str, target: &str) -> String {
    let t = target.replace('\\', "/");
    if let Some(stripped) = t.strip_prefix('/') {
        return stripped.to_string();
    }
    let mut parts: Vec<&str> = base_dir
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    for seg in t.split('/') {
        if seg == ".." {
            parts.pop();
        } else if !seg.is_empty() && seg != "." {
            parts.push(seg);
        }
    }
    parts.join("/")
}

fn render_pptx_slide1_xml(
    bytes: &[u8],
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    // Pick lowest-numbered slide XML (normally slide1.xml)
    let mut slides: Vec<(usize, String)> = Vec::new();
    for i in 0..zip.len() {
        if let Ok(f) = zip.by_index(i) {
            let n = f.name().to_string();
            if n.starts_with("ppt/slides/slide") && n.ends_with(".xml") {
                let num = n
                    .trim_start_matches("ppt/slides/slide")
                    .trim_end_matches(".xml")
                    .parse::<usize>()
                    .unwrap_or(9999);
                slides.push((num, n));
            }
        }
    }
    slides.sort_by_key(|(n, _)| *n);
    let Some((slide_num, slide_path)) = slides.into_iter().next() else {
        return false;
    };

    let mut xml = String::new();
    if zip
        .by_name(&slide_path)
        .ok()
        .and_then(|f| f.take(1024 * 1024).read_to_string(&mut xml).ok())
        .is_none()
    {
        return false;
    }

    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut paragraphs: Vec<String> = Vec::new();
    let mut cur_p = String::new();
    let mut in_p = false;
    let mut in_t = false;
    let mut in_bg = false;
    let mut bg_rgb: Option<[u8; 3]> = None;
    let mut embed_ids: Vec<String> = Vec::new();

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"bg" => in_bg = true,
                    b"p" => {
                        in_p = true;
                        cur_p.clear();
                    }
                    b"t" if in_p => in_t = true,
                    b"blip" if embed_ids.len() < 2 => {
                        for a in e.attributes().flatten() {
                            if a.key.local_name().as_ref() == b"embed" {
                                embed_ids.push(String::from_utf8_lossy(&a.value).into_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"srgbClr" && in_bg && bg_rgb.is_none() {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"val" {
                            bg_rgb = parse_xml_hex_rgb(&String::from_utf8_lossy(&a.value));
                        }
                    }
                } else if n.as_ref() == b"blip" && embed_ids.len() < 2 {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"embed" {
                            embed_ids.push(String::from_utf8_lossy(&a.value).into_owned());
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_t => {
                if let Ok(u) = t.unescape() {
                    cur_p.push_str(&u);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"bg" => in_bg = false,
                    b"t" => in_t = false,
                    b"p" if in_p => {
                        in_p = false;
                        let tr = cur_p.trim().to_string();
                        if !tr.is_empty() && paragraphs.len() < 10 {
                            paragraphs.push(tr);
                        }
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let rels_path = format!("ppt/slides/_rels/slide{}.xml.rels", slide_num);
    let img = parse_rels_image_target(&mut zip, &rels_path, "ppt/slides", &embed_ids)
        .and_then(|p| decode_zip_image_rgba(&mut zip, &p));

    if paragraphs.is_empty() && img.is_none() && bg_rgb.is_none() {
        return false;
    }
    let blocks: Vec<(bool, String)> = paragraphs
        .into_iter()
        .enumerate()
        .map(|(i, s)| (i == 0, s))
        .collect();
    draw_page_or_slide_preview(
        fb,
        mask,
        w,
        h,
        vx,
        vy,
        vw,
        vh,
        false,
        bg_rgb.unwrap_or([0xF8, 0xFA, 0xFC]),
        [0xD2, 0x47, 0x26], // PowerPoint coral-orange accent rule
        &blocks,
        img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())),
    );
    true
}

fn render_odp_slide1_xml(
    bytes: &[u8],
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    let mut xml = String::new();
    if zip
        .by_name("content.xml")
        .ok()
        .and_then(|f| f.take(1024 * 1024).read_to_string(&mut xml).ok())
        .is_none()
    {
        return false;
    }

    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut in_page = false;
    let mut in_text = false;
    let mut cur = String::new();
    let mut blocks: Vec<(bool, String)> = Vec::new();
    let mut img_href: Option<String> = None;

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"page" {
                    in_page = true;
                } else if in_page && (n.as_ref() == b"p" || n.as_ref() == b"h") {
                    in_text = true;
                    cur.clear();
                } else if in_page && n.as_ref() == b"image" && img_href.is_none() {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"href" {
                            img_href = Some(String::from_utf8_lossy(&a.value).into_owned());
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                if in_page && e.local_name().as_ref() == b"image" && img_href.is_none() {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"href" {
                            img_href = Some(String::from_utf8_lossy(&a.value).into_owned());
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_text => {
                if let Ok(u) = t.unescape() {
                    cur.push_str(&u);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if in_text && (n.as_ref() == b"p" || n.as_ref() == b"h") {
                    in_text = false;
                    let tr = cur.trim().to_string();
                    if !tr.is_empty() && blocks.len() < 10 {
                        blocks.push((blocks.is_empty(), tr));
                    }
                } else if n.as_ref() == b"page" && in_page {
                    break;
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let img = img_href.and_then(|p| decode_zip_image_rgba(&mut zip, &p));
    if blocks.is_empty() && img.is_none() {
        return false;
    }
    draw_page_or_slide_preview(
        fb,
        mask,
        w,
        h,
        vx,
        vy,
        vw,
        vh,
        false,
        [0xF8, 0xFA, 0xFC],
        [0xD2, 0x47, 0x26],
        &blocks,
        img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())),
    );
    true
}

fn render_docx_page1_xml(
    bytes: &[u8],
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    let mut xml = String::new();
    if zip
        .by_name("word/document.xml")
        .ok()
        .and_then(|f| f.take(1024 * 1024).read_to_string(&mut xml).ok())
        .is_none()
    {
        return false;
    }

    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut blocks: Vec<(bool, String)> = Vec::new();
    let mut in_p = false;
    let mut in_t = false;
    let mut cur_heading = false;
    let mut cur_p = String::new();
    let mut embed_ids: Vec<String> = Vec::new();
    let mut seen_p = 0usize;

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"p" => {
                        in_p = true;
                        cur_heading = false;
                        cur_p.clear();
                    }
                    b"pStyle" if in_p => {
                        for a in e.attributes().flatten() {
                            if a.key.local_name().as_ref() == b"val" {
                                let v = String::from_utf8_lossy(&a.value).to_ascii_lowercase();
                                if v.contains("heading") || v.contains("title") {
                                    cur_heading = true;
                                }
                            }
                        }
                    }
                    b"t" if in_p => in_t = true,
                    b"blip" if embed_ids.len() < 2 => {
                        for a in e.attributes().flatten() {
                            if a.key.local_name().as_ref() == b"embed" {
                                embed_ids.push(String::from_utf8_lossy(&a.value).into_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"pStyle" && in_p {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"val" {
                            let v = String::from_utf8_lossy(&a.value).to_ascii_lowercase();
                            if v.contains("heading") || v.contains("title") {
                                cur_heading = true;
                            }
                        }
                    }
                } else if n.as_ref() == b"blip" && embed_ids.len() < 2 {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"embed" {
                            embed_ids.push(String::from_utf8_lossy(&a.value).into_owned());
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_t => {
                if let Ok(u) = t.unescape() {
                    cur_p.push_str(&u);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"t" {
                    in_t = false;
                } else if n.as_ref() == b"p" && in_p {
                    in_p = false;
                    seen_p += 1;
                    let tr = cur_p.trim().to_string();
                    if !tr.is_empty() {
                        let is_h = cur_heading
                            || (blocks.is_empty() && tr.len() < 80 && !tr.ends_with('.'));
                        blocks.push((is_h, tr));
                    }
                    if blocks.len() >= 10 || seen_p >= 24 {
                        break;
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let img = if !embed_ids.is_empty() {
        parse_rels_image_target(&mut zip, "word/_rels/document.xml.rels", "word", &embed_ids)
            .and_then(|p| decode_zip_image_rgba(&mut zip, &p))
    } else {
        None
    };

    if blocks.is_empty() && img.is_none() {
        return false;
    }
    draw_page_or_slide_preview(
        fb,
        mask,
        w,
        h,
        vx,
        vy,
        vw,
        vh,
        true,
        [0xFF, 0xFF, 0xFF],
        [0x2B, 0x57, 0x9A], // Word classic blue accent rule
        &blocks,
        img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())),
    );
    true
}

fn render_odt_page1_xml(
    bytes: &[u8],
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) -> bool {
    let is_zip = bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]);
    let mut xml = String::new();
    let img = if is_zip {
        let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
            return false;
        };
        if zip
            .by_name("content.xml")
            .ok()
            .and_then(|f| f.take(1024 * 1024).read_to_string(&mut xml).ok())
            .is_none()
        {
            return false;
        }
        extract_first_odt_image_href(&xml).and_then(|p| decode_zip_image_rgba(&mut zip, &p))
    } else {
        xml = String::from_utf8_lossy(&bytes[..bytes.len().min(1024 * 1024)]).into_owned();
        None
    };

    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut in_text = false;
    let mut is_h = false;
    let mut cur = String::new();
    let mut blocks: Vec<(bool, String)> = Vec::new();

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"h" {
                    in_text = true;
                    is_h = true;
                    cur.clear();
                } else if n.as_ref() == b"p" {
                    in_text = true;
                    is_h = false;
                    cur.clear();
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_text => {
                if let Ok(u) = t.unescape() {
                    cur.push_str(&u);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if in_text && (n.as_ref() == b"h" || n.as_ref() == b"p") {
                    in_text = false;
                    let tr = cur.trim().to_string();
                    if !tr.is_empty() {
                        blocks.push((is_h || (blocks.is_empty() && tr.len() < 80), tr));
                        if blocks.len() >= 10 {
                            break;
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if blocks.is_empty() && img.is_none() {
        return false;
    }
    draw_page_or_slide_preview(
        fb,
        mask,
        w,
        h,
        vx,
        vy,
        vw,
        vh,
        true,
        [0xFF, 0xFF, 0xFF],
        [0x2B, 0x57, 0x9A],
        &blocks,
        img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())),
    );
    true
}

fn extract_first_odt_image_href(xml: &str) -> Option<String> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut seen = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Empty(e)) | Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"p" || n.as_ref() == b"h" {
                    seen += 1;
                    if seen > 16 {
                        return None;
                    }
                } else if n.as_ref() == b"image" {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"href" {
                            return Some(String::from_utf8_lossy(&a.value).into_owned());
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn draw_page_or_slide_preview(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    is_doc_page: bool,
    bg_rgb: [u8; 3],
    accent_rgb: [u8; 3],
    blocks: &[(bool, String)],
    img: Option<(usize, usize, &[u8])>,
) {
    let pad = (vw / 42).max(2);
    let max_w = vw.saturating_sub(pad * 2).max(24);
    let max_h = vh.saturating_sub(pad).max(24);

    let (px, py, pw, ph) = if is_doc_page {
        let sheet_w = ((max_w as f32 * 0.92) as usize).max(24);
        (vx + (vw - sheet_w) / 2, vy + pad / 2, sheet_w, max_h)
    } else {
        // Crisp 16:9 slide frame fitted inside viewport
        let target_ratio = 16.0 / 9.0;
        let mut sw = max_w;
        let mut sh = ((sw as f32) / target_ratio).round() as usize;
        if sh > max_h {
            sh = max_h;
            sw = ((sh as f32) * target_ratio).round() as usize;
        }
        (vx + (vw - sw) / 2, vy + (vh - sh) / 2, sw.max(24), sh.max(24))
    };

    fill_rect_masked(
        fb,
        mask,
        w,
        h,
        px,
        py,
        pw,
        ph,
        [bg_rgb[0], bg_rgb[1], bg_rgb[2], 255],
    );
    // Accent bar (top bar for docs, left edge ribbon for slides)
    if is_doc_page {
        let bar_h = (ph / 28).max(3);
        fill_rect_masked(
            fb,
            mask,
            w,
            h,
            px,
            py,
            pw,
            bar_h,
            [accent_rgb[0], accent_rgb[1], accent_rgb[2], 255],
        );
    } else {
        let bar_w = (pw / 40).max(4);
        fill_rect_masked(
            fb,
            mask,
            w,
            h,
            px,
            py,
            bar_w,
            ph,
            [accent_rgb[0], accent_rgb[1], accent_rgb[2], 255],
        );
    }
    draw_rect_border_masked(fb, mask, w, h, px, py, pw, ph, [0xC7, 0xD0, 0xDC, 255]);

    let dark_bg = rgb_luma(bg_rgb) < 128.0;
    let title_col = if dark_bg {
        [0xF8, 0xFA, 0xFC, 255]
    } else {
        [0x0F, 0x17, 0x2A, 255]
    };
    let body_col = if dark_bg {
        [0xCB, 0xD5, 0xE1, 255]
    } else {
        [0x33, 0x41, 0x55, 255]
    };
    let muted_line = if dark_bg {
        [0x47, 0x55, 0x69, 255]
    } else {
        [0xE2, 0xE8, 0xF0, 255]
    };

    let m_x = (pw / 16).max(8);
    let mut tx = px + m_x;
    let mut ty = py + if is_doc_page { (ph / 10).max(10) } else { (ph / 9).max(10) };
    let clip_y1 = py + ph.saturating_sub(4);
    let mut text_right = px + pw.saturating_sub(m_x);

    // Embedded image placed neatly on the right side for slides or below title for docs
    if let Some((iw, ih, src)) = img {
        if !is_doc_page {
            let box_w = (pw * 38 / 100).max(24);
            let box_h = ph.saturating_sub(m_x * 2).max(20);
            let bx = px + pw - m_x / 2 - box_w;
            let by = py + (ph - box_h) / 2;
            blit_masked(fb, mask, w, h, bx, by, box_w, box_h, src, iw, ih, false);
            text_right = bx.saturating_sub(6);
        }
    }
    if !is_doc_page {
        tx += 2;
    }

    let avail_w = text_right.saturating_sub(tx).max(18);
    let body_max_chars = (avail_w / 6).max(4);
    let title_scale = if w >= 200 && pw >= 150 { 2 } else { 1 };
    let title_max_chars = (avail_w / (6 * title_scale)).max(4);

    let mut drew_doc_img = false;
    for (bi, (is_heading, text)) in blocks.iter().enumerate() {
        if ty + 8 >= clip_y1 {
            break;
        }
        if *is_heading && bi == 0 {
            let lines = wrap_words(text, title_max_chars, 2);
            for line in lines {
                if ty + 7 * title_scale > clip_y1 {
                    break;
                }
                draw_text_5x7_clipped(
                    fb,
                    mask,
                    w,
                    h,
                    tx,
                    ty,
                    text_right,
                    clip_y1,
                    &line,
                    title_col,
                    title_scale,
                );
                ty += 7 * title_scale + 4;
            }
            // Subtle divider under title
            if ty + 3 < clip_y1 {
                fill_rect_masked(
                    fb,
                    mask,
                    w,
                    h,
                    tx,
                    ty,
                    avail_w.min(if is_doc_page { avail_w } else { avail_w * 2 / 3 }),
                    2,
                    [accent_rgb[0], accent_rgb[1], accent_rgb[2], 180],
                );
                ty += 6;
            }
            if is_doc_page && !drew_doc_img {
                if let Some((iw, ih, src)) = img {
                    let img_h = (ph * 36 / 100).min(clip_y1.saturating_sub(ty));
                    if img_h >= 20 {
                        blit_masked(fb, mask, w, h, tx, ty, avail_w, img_h, src, iw, ih, false);
                        ty += img_h + 6;
                        drew_doc_img = true;
                    }
                }
            }
        } else if *is_heading {
            ty += 2;
            let lines = wrap_words(text, body_max_chars, 1);
            if let Some(line) = lines.first() {
                draw_text_5x7_clipped(
                    fb,
                    mask,
                    w,
                    h,
                    tx,
                    ty,
                    text_right,
                    clip_y1,
                    line,
                    [accent_rgb[0], accent_rgb[1], accent_rgb[2], 255],
                    1,
                );
                ty += 10;
            }
        } else {
            let wrap_w = if is_doc_page {
                body_max_chars
            } else {
                body_max_chars.saturating_sub(2).max(4)
            };
            let lines = wrap_words(text, wrap_w, if is_doc_page { 3 } else { 2 });
            for (li, line) in lines.into_iter().enumerate() {
                if ty + 8 > clip_y1 {
                    break;
                }
                let full = if is_doc_page {
                    line
                } else if li == 0 {
                    format!("- {}", line)
                } else {
                    format!("  {}", line)
                };
                draw_text_5x7_clipped(
                    fb,
                    mask,
                    w,
                    h,
                    tx,
                    ty,
                    text_right,
                    clip_y1,
                    &full,
                    body_col,
                    1,
                );
                ty += 10;
            }
            ty += 2;
        }
    }

    // If a Word doc had no text above the fold but had an image, show it prominently
    if is_doc_page && !drew_doc_img {
        if let Some((iw, ih, src)) = img {
            let img_h = clip_y1.saturating_sub(ty);
            if img_h >= 16 {
                blit_masked(fb, mask, w, h, tx, ty, avail_w, img_h, src, iw, ih, false);
            }
        }
    }

    // Subtle bottom rule lines only when page had very little text (never over real lines)
    if blocks.len() <= 1 && img.is_none() {
        for _ in 0..3 {
            if ty + 5 >= clip_y1 {
                break;
            }
            fill_rect_masked(fb, mask, w, h, tx, ty, avail_w * 3 / 4, 2, muted_line);
            ty += 8;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn try_render_spreadsheet_thumbnail(
    input: &Path,
    bytes: &[u8],
    ext_lower: &str,
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) -> bool {
    let rows = match ext_lower {
        "xlsx" | "xlsm" | "xltx" | "xltm" => extract_xlsx_top_left(bytes),
        "ods" | "ots" | "fods" => extract_ods_top_left(bytes),
        "csv" | "tsv" => extract_delimited_top_left(bytes, ext_lower),
        _ => None,
    };

    if let Some(grid) = rows {
        if grid
            .iter()
            .any(|r| r.iter().any(|c| !c.text.trim().is_empty() || c.bg.is_some()))
        {
            draw_spreadsheet_corner_masked(fb, mask, w, h, vx, vy, vw, vh, &grid);
            return true;
        }
    }

    // Fallback for binary legacy/proprietary sheets (.xls, .xlsb, .numbers): cached PDF or ZIP preview
    if let Some(pdf_bytes) = try_read_cached_office_pdf(input) {
        if try_render_pdf_bytes(pdf_bytes, fb, mask, w, h, vx, vy, vw, vh, false) {
            return true;
        }
    }
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        return try_render_embedded_zip_thumb(
            bytes,
            &[
                "docProps/thumbnail.jpeg",
                "docProps/thumbnail.jpg",
                "Thumbnails/thumbnail.png",
                "QuickLook/Thumbnail.jpg",
                "preview.jpg",
            ],
            fb,
            mask,
            w,
            h,
            vx,
            vy,
            vw,
            vh,
            false,
        );
    }
    false
}

fn looks_numeric_thumb(s: &str) -> bool {
    let t = s
        .trim()
        .trim_start_matches('$')
        .trim_start_matches('+')
        .trim_start_matches('-')
        .trim_end_matches('%')
        .replace(',', "");
    !t.is_empty() && t.parse::<f64>().is_ok()
}

fn parse_xlsx_cell_ref_thumb(r: &str) -> Option<(usize, usize)> {
    let mut col = 0usize;
    let mut saw_col = false;
    let mut row_s = String::new();
    for b in r.bytes() {
        if b.is_ascii_alphabetic() {
            saw_col = true;
            col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
        } else if b.is_ascii_digit() {
            row_s.push(b as char);
        }
    }
    if !saw_col {
        return None;
    }
    let row = row_s.parse::<usize>().ok()?;
    Some((row.saturating_sub(1), col.saturating_sub(1)))
}

fn parse_xlsx_fill_table(zip: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Vec<Option<[u8; 3]>> {
    let Ok(entry) = zip.by_name("xl/styles.xml") else {
        return Vec::new();
    };
    if entry.size() > 512 * 1024 {
        return Vec::new();
    }
    let mut xml = String::new();
    if entry.take(512 * 1024).read_to_string(&mut xml).is_err() {
        return Vec::new();
    }
    let mut fills: Vec<Option<[u8; 3]>> = Vec::new();
    let mut xfs: Vec<Option<[u8; 3]>> = Vec::new();
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut section = 0u8;
    let mut in_pat = false;
    let mut cur_fill: Option<[u8; 3]> = None;

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"fills" => section = 1,
                    b"cellXfs" => section = 2,
                    b"fill" if section == 1 => cur_fill = None,
                    b"patternFill" if section == 1 => {
                        in_pat = true;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"patternType"
                                && (a.value.as_ref() == b"none" || a.value.as_ref() == b"gray125")
                            {
                                in_pat = false;
                            }
                        }
                    }
                    b"xf" if section == 2 => {
                        let mut fid = 0usize;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"fillId" {
                                fid = String::from_utf8_lossy(&a.value).parse().unwrap_or(0);
                            }
                        }
                        xfs.push(fills.get(fid).copied().flatten());
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"fgColor" && section == 1 && in_pat {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"rgb" {
                            cur_fill = parse_xml_hex_rgb(&String::from_utf8_lossy(&a.value));
                        }
                    }
                } else if n.as_ref() == b"xf" && section == 2 {
                    let mut fid = 0usize;
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"fillId" {
                            fid = String::from_utf8_lossy(&a.value).parse().unwrap_or(0);
                        }
                    }
                    xfs.push(fills.get(fid).copied().flatten());
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"fills" | b"cellXfs" => section = 0,
                    b"patternFill" if section == 1 => in_pat = false,
                    b"fill" if section == 1 => fills.push(cur_fill),
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    xfs
}

fn extract_xlsx_top_left(bytes: &[u8]) -> Option<Vec<Vec<ThumbCell>>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let fill_xfs = parse_xlsx_fill_table(&mut zip);

    let mut ws_paths: Vec<(usize, String)> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        .map(|n| {
            let num = n
                .trim_start_matches("xl/worksheets/sheet")
                .trim_end_matches(".xml")
                .parse::<usize>()
                .unwrap_or(9999);
            (num, n)
        })
        .collect();
    ws_paths.sort_by_key(|(n, _)| *n);
    let (_, ws_path) = ws_paths.into_iter().next()?;

    let mut grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
    let mut needed_ss: Vec<(usize, usize, usize)> = Vec::new();
    let mut needed_set: HashSet<usize> = HashSet::new();

    {
        let ws = zip.by_name(&ws_path).ok()?;
        let mut r = quick_xml::Reader::from_reader(std::io::BufReader::new(ws.take(2 * 1024 * 1024)));
        let mut buf = Vec::new();
        let mut cur_row = 0usize;
        let mut cur_col = 0usize;
        let mut next_col = 0usize;
        let mut cell_t = String::new();
        let mut cell_s: Option<usize> = None;
        let mut in_v = false;
        let mut val = String::new();
        let mut saw_row = false;

        loop {
            match r.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Start(e)) => {
                    let n = e.local_name();
                    if n.as_ref() == b"row" {
                        next_col = 0;
                        let mut er = None;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"r" {
                                er = String::from_utf8_lossy(&a.value).parse::<usize>().ok();
                            }
                        }
                        cur_row = er
                            .map(|rv| rv.saturating_sub(1))
                            .unwrap_or(if saw_row { cur_row + 1 } else { 0 });
                        saw_row = true;
                        if cur_row >= SHEET_PREVIEW_ROWS {
                            break;
                        }
                    } else if n.as_ref() == b"c" {
                        cell_t.clear();
                        cell_s = None;
                        val.clear();
                        cur_col = next_col;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"r" => {
                                    if let Some((rr, cc)) =
                                        parse_xlsx_cell_ref_thumb(&String::from_utf8_lossy(&a.value))
                                    {
                                        cur_row = rr;
                                        cur_col = cc;
                                    }
                                }
                                b"t" => cell_t = String::from_utf8_lossy(&a.value).into_owned(),
                                b"s" => cell_s = String::from_utf8_lossy(&a.value).parse().ok(),
                                _ => {}
                            }
                        }
                        next_col = cur_col + 1;
                    } else if (n.as_ref() == b"v" || n.as_ref() == b"t")
                        && cur_row < SHEET_PREVIEW_ROWS
                        && cur_col < SHEET_PREVIEW_COLS
                    {
                        in_v = true;
                        val.clear();
                    }
                }
                Ok(quick_xml::events::Event::Empty(e)) => {
                    if e.local_name().as_ref() == b"c" {
                        let mut col_i = next_col;
                        let mut row_i = cur_row;
                        let mut si: Option<usize> = None;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"r" => {
                                    if let Some((rr, cc)) =
                                        parse_xlsx_cell_ref_thumb(&String::from_utf8_lossy(&a.value))
                                    {
                                        row_i = rr;
                                        col_i = cc;
                                    }
                                }
                                b"s" => si = String::from_utf8_lossy(&a.value).parse().ok(),
                                _ => {}
                            }
                        }
                        next_col = col_i + 1;
                        if row_i < SHEET_PREVIEW_ROWS && col_i < SHEET_PREVIEW_COLS {
                            if let Some(bg) = si.and_then(|i| fill_xfs.get(i).copied().flatten()) {
                                grid[row_i][col_i].bg = Some(bg);
                            }
                        }
                    }
                }
                Ok(quick_xml::events::Event::Text(t)) if in_v => {
                    if let Ok(u) = t.unescape() {
                        val.push_str(&u);
                    }
                }
                Ok(quick_xml::events::Event::End(e)) => {
                    let n = e.local_name();
                    if n.as_ref() == b"v" || n.as_ref() == b"t" {
                        in_v = false;
                    } else if n.as_ref() == b"c"
                        && cur_row < SHEET_PREVIEW_ROWS
                        && cur_col < SHEET_PREVIEW_COLS
                    {
                        let bg = cell_s.and_then(|i| fill_xfs.get(i).copied().flatten());
                        if cell_t == "s" {
                            if let Ok(ss_i) = val.trim().parse::<usize>() {
                                needed_ss.push((cur_row, cur_col, ss_i));
                                needed_set.insert(ss_i);
                            }
                            grid[cur_row][cur_col].bg = bg;
                        } else {
                            let resolved = if cell_t == "b" {
                                if val.trim() == "1" {
                                    "TRUE".to_string()
                                } else {
                                    "FALSE".to_string()
                                }
                            } else {
                                val.trim().to_string()
                            };
                            let is_num = cell_t != "inlineStr"
                                && cell_t != "str"
                                && cell_t != "b"
                                && looks_numeric_thumb(&resolved);
                            grid[cur_row][cur_col] = ThumbCell {
                                text: resolved,
                                bg,
                                is_num,
                            };
                        }
                    }
                }
                Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
    }

    // Stream xl/sharedStrings.xml with early exit once every needed string index is resolved
    if let Some(&max_needed) = needed_set.iter().max() {
        if let Ok(ss) = zip.by_name("xl/sharedStrings.xml") {
            let mut r = quick_xml::Reader::from_reader(std::io::BufReader::new(ss.take(4 * 1024 * 1024)));
            let mut buf = Vec::new();
            let mut si_idx = 0usize;
            let mut in_si = false;
            let mut in_t = false;
            let mut cur = String::new();
            let mut resolved: HashMap<usize, String> = HashMap::new();

            loop {
                match r.read_event_into(&mut buf) {
                    Ok(quick_xml::events::Event::Start(e)) => {
                        let n = e.local_name();
                        if n.as_ref() == b"si" {
                            in_si = true;
                            cur.clear();
                        } else if in_si && n.as_ref() == b"t" && needed_set.contains(&si_idx) {
                            in_t = true;
                        }
                    }
                    Ok(quick_xml::events::Event::Text(t)) if in_t => {
                        if let Ok(u) = t.unescape() {
                            cur.push_str(&u);
                        }
                    }
                    Ok(quick_xml::events::Event::End(e)) => {
                        let n = e.local_name();
                        if n.as_ref() == b"t" {
                            in_t = false;
                        } else if n.as_ref() == b"si" {
                            in_si = false;
                            if needed_set.contains(&si_idx) {
                                resolved.insert(si_idx, cur.trim().to_string());
                            }
                            si_idx += 1;
                            if si_idx > max_needed {
                                break;
                            }
                        }
                    }
                    Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                    _ => {}
                }
                buf.clear();
            }

            for (rr, cc, ss_i) in needed_ss {
                if let Some(txt) = resolved.get(&ss_i) {
                    grid[rr][cc].text = txt.clone();
                    grid[rr][cc].is_num = false;
                }
            }
        }
    }

    Some(grid)
}

fn extract_ods_top_left(bytes: &[u8]) -> Option<Vec<Vec<ThumbCell>>> {
    let xml = if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
        let f = zip.by_name("content.xml").ok()?;
        let mut s = String::new();
        f.take(2 * 1024 * 1024).read_to_string(&mut s).ok()?;
        s
    } else {
        String::from_utf8_lossy(&bytes[..bytes.len().min(2 * 1024 * 1024)]).into_owned()
    };

    let mut grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut in_table = false;
    let mut cur_row = 0usize;
    let mut cur_col = 0usize;
    let mut row_repeat = 1usize;
    let mut col_repeat = 1usize;
    let mut in_cell = false;
    let mut in_p = false;
    let mut cell_txt = String::new();

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"table" {
                    in_table = true;
                    cur_row = 0;
                } else if in_table && n.as_ref() == b"table-row" {
                    cur_col = 0;
                    row_repeat = 1;
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"number-rows-repeated" {
                            row_repeat = String::from_utf8_lossy(&a.value)
                                .parse::<usize>()
                                .unwrap_or(1)
                                .min(SHEET_PREVIEW_ROWS);
                        }
                    }
                } else if in_table && n.as_ref() == b"table-cell" {
                    in_cell = true;
                    cell_txt.clear();
                    col_repeat = 1;
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"number-columns-repeated" {
                            col_repeat = String::from_utf8_lossy(&a.value)
                                .parse::<usize>()
                                .unwrap_or(1)
                                .min(SHEET_PREVIEW_COLS + 1);
                        }
                    }
                } else if in_cell && n.as_ref() == b"p" {
                    in_p = true;
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                if in_table && e.local_name().as_ref() == b"table-cell" {
                    let mut rep = 1usize;
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"number-columns-repeated" {
                            rep = String::from_utf8_lossy(&a.value)
                                .parse::<usize>()
                                .unwrap_or(1)
                                .min(SHEET_PREVIEW_COLS + 1);
                        }
                    }
                    cur_col = cur_col.saturating_add(rep);
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_p => {
                if let Ok(u) = t.unescape() {
                    cell_txt.push_str(&u);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"p" {
                    in_p = false;
                } else if n.as_ref() == b"table-cell" && in_cell {
                    in_cell = false;
                    let tr = cell_txt.trim();
                    let is_num = looks_numeric_thumb(tr);
                    for dr in 0..row_repeat {
                        let rr = cur_row + dr;
                        if rr >= SHEET_PREVIEW_ROWS {
                            break;
                        }
                        for dc in 0..col_repeat {
                            let cc = cur_col + dc;
                            if cc >= SHEET_PREVIEW_COLS {
                                break;
                            }
                            if !tr.is_empty() {
                                grid[rr][cc] = ThumbCell {
                                    text: tr.to_string(),
                                    bg: None,
                                    is_num,
                                };
                            }
                        }
                    }
                    cur_col = cur_col.saturating_add(col_repeat);
                } else if n.as_ref() == b"table-row" && in_table {
                    cur_row = cur_row.saturating_add(row_repeat);
                    if cur_row >= SHEET_PREVIEW_ROWS {
                        break;
                    }
                } else if n.as_ref() == b"table" && in_table {
                    break;
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    Some(grid)
}

fn extract_delimited_top_left(bytes: &[u8], ext: &str) -> Option<Vec<Vec<ThumbCell>>> {
    let head = &bytes[..bytes.len().min(16_384)];
    let text = String::from_utf8_lossy(head);
    let first_line = text.lines().find(|l| !l.trim().is_empty())?;
    let delim = if ext == "tsv" {
        '\t'
    } else if first_line.matches(';').count() > first_line.matches(',').count() {
        ';'
    } else {
        ','
    };

    let mut grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
    for (ri, line) in text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(SHEET_PREVIEW_ROWS)
        .enumerate()
    {
        let mut cols = Vec::new();
        let mut cur = String::new();
        let mut in_q = false;
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                if in_q && chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_q = !in_q;
                }
            } else if c == delim && !in_q {
                cols.push(std::mem::take(&mut cur));
                if cols.len() >= SHEET_PREVIEW_COLS {
                    break;
                }
            } else {
                cur.push(c);
            }
        }
        if cols.len() < SHEET_PREVIEW_COLS {
            cols.push(cur);
        }
        for (ci, raw) in cols.into_iter().take(SHEET_PREVIEW_COLS).enumerate() {
            let tr = raw.trim().to_string();
            let is_num = ri > 0 && looks_numeric_thumb(&tr);
            grid[ri][ci] = ThumbCell {
                text: tr,
                bg: None,
                is_num,
            };
        }
    }
    Some(grid)
}

#[allow(clippy::too_many_arguments)]
fn draw_spreadsheet_corner_masked(
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
    grid: &[Vec<ThumbCell>],
) {
    // Keep the enlarged A1..C5 corner clear of both the top octagon chamfers and bottom pill.
    let top_pad = (vh / 14).max(8);
    let side_pad = (vw / 24).max(6);
    let grid_h = ((vh.saturating_sub(top_pad) as f32) * 0.90).round() as usize;
    let gy = vy + top_pad;
    let gw = vw.saturating_sub(side_pad * 2).max(24);
    let gh = grid_h.max(24);

    let gutter_w = (gw / 9).clamp(13, 22);
    let hdr_h = (gh / 8).clamp(12, 18);
    let cols = SHEET_PREVIEW_COLS;
    let rows = SHEET_PREVIEW_ROWS;
    let cell_w = (gw.saturating_sub(gutter_w)) / cols;
    let cell_h = (gh.saturating_sub(hdr_h)) / rows;
    if cell_w < 8 || cell_h < 8 {
        return;
    }

    let total_w = gutter_w + cell_w * cols;
    let total_h = hdr_h + cell_h * rows;
    let gx = vx + (vw.saturating_sub(total_w)) / 2;

    // Bright spreadsheet sheet canvas + light header chrome
    fill_rect_masked(fb, mask, w, h, gx, gy, total_w, total_h, [0xFF, 0xFF, 0xFF, 255]);
    fill_rect_masked(fb, mask, w, h, gx, gy, total_w, hdr_h, [0xED, 0xF1, 0xF5, 255]);
    fill_rect_masked(fb, mask, w, h, gx, gy, gutter_w, total_h, [0xED, 0xF1, 0xF5, 255]);

    // Excel emerald corner accent underline along column headers
    let excel_green = [0x21, 0x73, 0x46, 255];
    fill_rect_masked(fb, mask, w, h, gx, gy, total_w, 3, excel_green);

    let row1_looks_header = grid
        .first()
        .map(|r| r.iter().any(|c| !c.text.is_empty() && !c.is_num))
        .unwrap_or(false);

    // Fill cell backgrounds & text
    for ri in 0..rows {
        let cy0 = gy + hdr_h + ri * cell_h;
        for ci in 0..cols {
            let cx0 = gx + gutter_w + ci * cell_w;
            let cell = grid
                .get(ri)
                .and_then(|r| r.get(ci));

            let bg_rgb = cell.and_then(|c| c.bg).or_else(|| {
                if ri == 0 && row1_looks_header {
                    Some([0xE6, 0xF4, 0xEA])
                } else if ri % 2 == 1 {
                    Some([0xF8, 0xFA, 0xFC])
                } else {
                    None
                }
            });
            if let Some(bg) = bg_rgb {
                fill_rect_masked(
                    fb,
                    mask,
                    w,
                    h,
                    cx0 + 1,
                    cy0 + 1,
                    cell_w.saturating_sub(1),
                    cell_h.saturating_sub(1),
                    [bg[0], bg[1], bg[2], 255],
                );
            }

            if let Some(cell) = cell {
                if !cell.text.is_empty() {
                    let dark_bg = bg_rgb.map(rgb_luma).unwrap_or(255.0) < 128.0;
                    let text_col = if dark_bg {
                        [0xF8, 0xFA, 0xFC, 255]
                    } else if ri == 0 && row1_looks_header {
                        [0x0F, 0x17, 0x2A, 255]
                    } else {
                        [0x1E, 0x29, 0x3B, 255]
                    };
                    let max_chars = (cell_w.saturating_sub(7) / 6).max(1);
                    let snippet: String = cell.text.chars().take(max_chars).collect();
                    let text_px_w = snippet.chars().count() * 6;
                    let ty = cy0 + cell_h.saturating_sub(7) / 2;
                    let tx = if cell.is_num && text_px_w + 5 < cell_w {
                        cx0 + cell_w - 4 - text_px_w
                    } else {
                        cx0 + 4
                    };
                    draw_text_5x7_clipped(
                        fb,
                        mask,
                        w,
                        h,
                        tx,
                        ty,
                        cx0 + cell_w.saturating_sub(2),
                        cy0 + cell_h.saturating_sub(1),
                        &snippet,
                        text_col,
                        1,
                    );
                }
            }
        }
    }

    // Crisp gridlines
    let grid_line = [0xCB, 0xD5, 0xE1, 255];
    for ri in 0..=rows {
        let ly = gy + hdr_h + ri * cell_h;
        draw_hline_masked(fb, mask, w, h, gx, gx + total_w, ly, grid_line);
    }
    for ci in 0..=cols {
        let lx = gx + gutter_w + ci * cell_w;
        draw_vline_masked(fb, mask, w, h, lx, gy, gy + total_h, grid_line);
    }
    draw_rect_border_masked(fb, mask, w, h, gx, gy, total_w, total_h, [0x94, 0xA3, 0xB8, 255]);

    // Active A1 cell highlight ring so top-left origin is unmistakable
    draw_rect_border_masked(fb, mask, w, h, gx + gutter_w, gy + hdr_h, cell_w + 1, cell_h + 1, excel_green);
    draw_rect_border_masked(
        fb,
        mask,
        w,
        h,
        gx + gutter_w + 1,
        gy + hdr_h + 1,
        cell_w.saturating_sub(1),
        cell_h.saturating_sub(1),
        excel_green,
    );

    // Column letters (A, B, C) & row numbers (1..5)
    let hdr_col = [0x33, 0x41, 0x55, 255];
    for ci in 0..cols {
        let lbl = char::from(b'A' + ci as u8).to_string();
        let tx = gx + gutter_w + ci * cell_w + cell_w.saturating_sub(5) / 2;
        let ty = gy + hdr_h.saturating_sub(7) / 2 + 1;
        draw_text_5x7_clipped(
            fb,
            mask,
            w,
            h,
            tx,
            ty,
            gx + gutter_w + (ci + 1) * cell_w,
            gy + hdr_h,
            &lbl,
            hdr_col,
            1,
        );
    }
    for ri in 0..rows {
        let lbl = (ri + 1).to_string();
        let tx = gx + gutter_w.saturating_sub(5) / 2;
        let ty = gy + hdr_h + ri * cell_h + cell_h.saturating_sub(7) / 2;
        draw_text_5x7_clipped(
            fb,
            mask,
            w,
            h,
            tx,
            ty,
            gx + gutter_w,
            gy + hdr_h + (ri + 1) * cell_h,
            &lbl,
            hdr_col,
            1,
        );
    }
}

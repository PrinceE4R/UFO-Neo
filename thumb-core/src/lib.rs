#![allow(dead_code)]
//! Standalone, zero-process-spawning thumbnail renderer statically linked into `ufo_neo_thumb.dll`.
//!
//! Safety guarantees for Windows Explorer (`dllhost.exe` surrogate):
//! - Never spawns any child process (`ufo-neo.exe`, `ffmpeg`, etc.).
//! - Never loads system fonts (`fontdb::load_system_fonts()` is never called).
//! - Never performs filesystem or registry I/O (operates purely on caller-provided bytes).
//! - Enforces strict input, ZIP, XML, SVG, and image dimension/allocation limits.
//! - Wraps entry point in `std::panic::catch_unwind` so panics never unwind across C ABI.

mod cad;
mod mesh;

use flate2::read::GzDecoder;
use image::Limits;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

const MAX_STREAM_BYTES: usize = 48 * 1024 * 1024;
const MAX_RASTER_DIM: u32 = 8_192;
const MAX_RASTER_ALLOC: u64 = 160 * 1024 * 1024;
const MAX_SVG_BYTES: usize = 2 * 1024 * 1024;
const MAX_SVGZ_OUT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_EMBEDDED_THUMB_BYTES: u64 = 4 * 1024 * 1024;
const MAX_XML_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SHARED_STRINGS_BYTES: u64 = 4 * 1024 * 1024;
const SHEET_PREVIEW_ROWS: usize = 5;
const SHEET_PREVIEW_COLS: usize = 3;

const BG_DARK: [u8; 4] = [0x11, 0x13, 0x17, 0xFF];
const BG_DEEP: [u8; 4] = [0x0A, 0x0B, 0x0E, 0xFF];
const OUTLINE_WHITE: [u8; 4] = [0xF0, 0xF2, 0xF6, 0xFF];
const ACCENT_LIME: [u8; 4] = [0xC8, 0xFD, 0x04, 0xFF];
const INK_BLACK: [u8; 4] = [0x08, 0x09, 0x0A, 0xFF];
const TEXT_LIGHT: [u8; 4] = [0xE8, 0xEB, 0xF2, 0xFF];
const TEXT_MUTED: [u8; 4] = [0x82, 0x89, 0x98, 0xFF];
const LINE_DIM: [u8; 4] = [0x2A, 0x2F, 0x3A, 0xFF];

/// C-ABI entrypoint invoked by `ufo_neo_thumb.dll` inside `dllhost.exe`.
/// Writes premultiplied BGRA pixels (`dim * dim * 4` bytes) into `out_bgra`.
/// Returns `0` on success, non-zero on error.
#[no_mangle]
pub unsafe extern "C" fn ufo_render_thumbnail_bgra(
    data: *const u8,
    len: usize,
    ext_utf8: *const std::os::raw::c_char,
    dim: u32,
    out_bgra: *mut u8,
    out_cap: usize,
) -> i32 {
    let result = std::panic::catch_unwind(|| {
        if data.is_null() || out_bgra.is_null() || len == 0 || len > MAX_STREAM_BYTES {
            return -1;
        }
        let d = dim.clamp(64, 512);
        let needed = (d as usize) * (d as usize) * 4;
        if out_cap < needed {
            return -2;
        }
        let bytes = std::slice::from_raw_parts(data, len);
        let ext = if ext_utf8.is_null() {
            String::new()
        } else {
            std::ffi::CStr::from_ptr(ext_utf8)
                .to_string_lossy()
                .trim_start_matches('.')
                .to_ascii_lowercase()
        };

        let rgba = render_card(bytes, &ext, d);
        if rgba.len() < needed {
            return -3;
        }
        let out = std::slice::from_raw_parts_mut(out_bgra, needed);
        // Premultiplied BGRA for Win32 CreateDIBSection / WTSAT_ARGB
        for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
            let a = src[3] as u32;
            dst[0] = ((src[2] as u32 * a + 127) / 255) as u8;
            dst[1] = ((src[1] as u32 * a + 127) / 255) as u8;
            dst[2] = ((src[0] as u32 * a + 127) / 255) as u8;
            dst[3] = src[3];
        }
        0
    });
    result.unwrap_or(-99)
}

/// C-ABI entrypoint to wrap a Media Foundation BGRA video frame inside UFO Neo's video card.
#[no_mangle]
pub unsafe extern "C" fn ufo_render_video_frame_bgra(
    frame_bgra: *const u8,
    fw: u32,
    fh: u32,
    ext_utf8: *const std::os::raw::c_char,
    dim: u32,
    out_bgra: *mut u8,
    out_cap: usize,
) -> i32 {
    let result = std::panic::catch_unwind(|| {
        if frame_bgra.is_null() || out_bgra.is_null() || fw == 0 || fh == 0 || fw > 4096 || fh > 4096 {
            return -1;
        }
        let d = dim.clamp(64, 512);
        let needed = (d as usize) * (d as usize) * 4;
        if out_cap < needed {
            return -2;
        }
        let src_len = (fw as usize) * (fh as usize) * 4;
        let bgra_src = std::slice::from_raw_parts(frame_bgra, src_len);
        let mut rgba_src = Vec::with_capacity(src_len);
        for px in bgra_src.chunks_exact(4) {
            rgba_src.push(px[2]);
            rgba_src.push(px[1]);
            rgba_src.push(px[0]);
            rgba_src.push(255);
        }
        let _ = ext_utf8;
        let w = d as usize;
        let h = d as usize;
        let mut fb = vec![0u8; w * h * 4];
        render_frameless_image_with_play(&mut fb, w, h, &rgba_src, fw as usize, fh as usize, true);

        let out = std::slice::from_raw_parts_mut(out_bgra, needed);
        for (src, dst) in fb.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
            let a = src[3] as u32;
            dst[0] = ((src[2] as u32 * a + 127) / 255) as u8;
            dst[1] = ((src[1] as u32 * a + 127) / 255) as u8;
            dst[2] = ((src[0] as u32 * a + 127) / 255) as u8;
            dst[3] = src[3];
        }
        0
    });
    result.unwrap_or(-99)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Raster,
    VectorSvg,
    VectorEps,
    VectorMeta,
    WordDoc,
    OdtDoc,
    PowerPoint,
    OdpPresentation,
    Keynote,
    SpreadsheetXlsx,
    SpreadsheetOds,
    SpreadsheetCsv,
    Pdf,
    Psd,
    ZipImage,
    Model3D,
    Cad,
    Print3D,
    Audio,
    Video,
    Font,
    Archive,
    Binary,
    Web,
    Text,
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThumbStyle {
    DocPortrait,
    PhotoLandscape,
    VectorSquare,
    MeshHexagon,
    CadOctagon,
    PrintDiamond,
    AudioVinyl,
    VideoLandscape,
    CodeSquare,
    BinaryHexagon,
    WebBrowser,
    DataOctagon,
    FontSquare,
    OfficeLandscape,
    ArchiveFolder,
    GenericDogEar,
}

#[derive(Debug, Clone, Copy)]
struct AdaptiveCardRect {
    cy: f32,
    bx: f32,
    by: f32,
    r: f32,
}

fn classify(bytes: &[u8], ext: &str) -> (Kind, &'static str) {
    // Magic bytes first for stream-based callers where ext may be empty.
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return (Kind::Raster, "PNG");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return (Kind::Raster, "JPG");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return (Kind::Raster, "GIF");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return (Kind::Raster, "WEBP");
    }
    if bytes.starts_with(b"BM") && matches!(ext, "bmp" | "dib" | "") {
        return (Kind::Raster, "BMP");
    }
    if bytes.starts_with(b"qoif") {
        return (Kind::Raster, "QOI");
    }
    if bytes.starts_with(&[0x76, 0x2F, 0x31, 0x01]) {
        return (Kind::Raster, "EXR");
    }
    if bytes.starts_with(b"#?RADIANCE") || bytes.starts_with(b"#?RGBE") {
        return (Kind::Raster, "HDR");
    }
    if bytes.starts_with(b"DDS ") {
        return (Kind::Raster, "DDS");
    }
    if bytes.starts_with(b"8BPS") {
        return (Kind::Psd, "PSD");
    }
    if bytes.starts_with(b"%PDF-") {
        return (Kind::Pdf, "PDF");
    }
    if bytes.starts_with(b"%!PS") || bytes.starts_with(&[0xC5, 0xD0, 0xD3, 0xC6]) {
        return (Kind::VectorEps, "EPS");
    }
    if (bytes.len() >= 44 && bytes.starts_with(&[0x01, 0x00, 0x00, 0x00]) && &bytes[40..44] == b" EMF")
        || bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
    {
        return (Kind::VectorMeta, "EMF");
    }
    if bytes.starts_with(b"glTF") {
        return (Kind::Model3D, "GLB");
    }
    if bytes.starts_with(b"Kaydara FBX Binary") || bytes.starts_with(b"; FBX ") {
        return (Kind::Model3D, "FBX");
    }
    if bytes.starts_with(b"wOFF")
        || bytes.starts_with(b"OTTO")
        || bytes.starts_with(b"ttcf")
        || bytes.starts_with(b"true")
        || (bytes.len() >= 12 && bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) && matches!(ext, "ttf" | "otf" | ""))
    {
        return (Kind::Font, "FONT");
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) || bytes.starts_with(b"FLV\x01")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"AVI ")
    {
        return (Kind::Video, "VIDEO");
    }
    if bytes.starts_with(b"ID3")
        || bytes.starts_with(b"fLaC")
        || bytes.starts_with(b"OggS")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE")
        || (bytes.len() >= 12 && &bytes[0..4] == b"FORM" && &bytes[8..12] == b"AIFF")
    {
        return (Kind::Audio, "AUDIO");
    }
    if bytes.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C])
        || bytes.starts_with(b"Rar!\x1A\x07")
        || bytes.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00])
        || bytes.starts_with(&[0x28, 0xB5, 0x2F, 0xFD])
    {
        return (Kind::Archive, "ZIP");
    }
    if bytes.starts_with(b"MZ") || bytes.starts_with(b"\x7FELF") || bytes.starts_with(b"\x00asm") {
        return (Kind::Binary, "BIN");
    }
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) || bytes.starts_with(&[0x50, 0x4B, 0x05, 0x06]) {
        match ext {
            "docx" | "docm" | "dotx" | "dotm" | "pages" => return (Kind::WordDoc, "DOCX"),
            "odt" => return (Kind::OdtDoc, "ODT"),
            "pptx" | "pptm" | "ppsx" | "potx" => return (Kind::PowerPoint, "PPTX"),
            "odp" | "otp" => return (Kind::OdpPresentation, "ODP"),
            "key" => return (Kind::Keynote, "KEY"),
            "xlsx" | "xlsm" | "xltx" | "xltm" => return (Kind::SpreadsheetXlsx, "XLSX"),
            "ods" | "ots" => return (Kind::SpreadsheetOds, "ODS"),
            "3mf" => return (Kind::Print3D, "3MF"),
            "ora" | "kra" => return (Kind::ZipImage, "IMG"),
            "epub" => return (Kind::Pdf, "EPUB"),
            _ => {
                if let Some(zip_kind) = sniff_zip_kind(bytes) {
                    return zip_kind;
                }
                return (Kind::Archive, "ZIP");
            }
        }
    }

    match ext {
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "webp" | "gif" | "bmp" | "dib" | "tif"
        | "tiff" | "tga" | "ico" | "qoi" | "ppm" | "pgm" | "pbm" | "pnm" | "hdr" | "exr" | "dds" => {
            (Kind::Raster, "IMG")
        }
        "psd" => (Kind::Psd, "PSD"),
        "ora" | "kra" => (Kind::ZipImage, "IMG"),
        "svg" | "svgz" => (Kind::VectorSvg, "SVG"),
        "eps" | "epsf" | "epsi" | "ps" | "ai" => (Kind::VectorEps, "EPS"),
        "emf" | "wmf" => (Kind::VectorMeta, "EMF"),
        "docx" | "docm" | "dotx" | "dotm" | "doc" | "pages" | "wps" => (Kind::WordDoc, "DOCX"),
        "odt" | "fodt" => (Kind::OdtDoc, "ODT"),
        "pptx" | "pptm" | "ppsx" | "potx" | "ppt" | "pps" => (Kind::PowerPoint, "PPTX"),
        "odp" | "otp" => (Kind::OdpPresentation, "ODP"),
        "key" => (Kind::Keynote, "KEY"),
        "xlsx" | "xlsm" | "xltx" | "xltm" => (Kind::SpreadsheetXlsx, "XLSX"),
        "ods" | "ots" | "fods" => (Kind::SpreadsheetOds, "ODS"),
        "csv" | "tsv" => (Kind::SpreadsheetCsv, "CSV"),
        "pdf" => (Kind::Pdf, "PDF"),
        "stl" | "3mf" => (Kind::Print3D, "STL"),
        "off" | "obj" | "glb" | "gltf" | "vrm" | "fbx" | "ply" | "3ds" | "dae" | "usd" | "usdz"
        | "splat" | "spz" | "ksplat" => (Kind::Model3D, "3D"),
        "step" | "stp" | "p21" | "iges" | "igs" | "brep" | "dxf" | "dwg" => (Kind::Cad, "CAD"),
        "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "wma" | "aiff" => {
            (Kind::Audio, "AUDIO")
        }
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "m4v" | "mpeg" => {
            (Kind::Video, "VIDEO")
        }
        "ttf" | "otf" | "woff" | "woff2" => (Kind::Font, "FONT"),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" => (Kind::Archive, "ZIP"),
        "exe" | "dll" | "sys" | "bin" | "elf" | "so" | "dylib" | "wasm" => (Kind::Binary, "BIN"),
        "html" | "htm" | "css" | "scss" | "url" => (Kind::Web, "HTML"),
        "txt" | "md" | "markdown" | "mdx" | "json" | "yaml" | "yml" | "toml" | "xml" | "rs"
        | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h" | "hpp" | "java" | "go"
        | "cs" | "sh" | "ps1" | "ini" | "cfg" | "conf" | "log" | "rst" | "tex" | "sql" => {
            (Kind::Text, "TXT")
        }
        _ => {
            let head = &bytes[..bytes.len().min(2048)];
            if !head.is_empty() {
                if let Ok(s) = std::str::from_utf8(head) {
                    let sl = s.to_ascii_lowercase();
                    if sl.contains("<svg") {
                        return (Kind::VectorSvg, "SVG");
                    }
                    if sl.contains("iso-10303-21") {
                        return (Kind::Cad, "STEP");
                    }
                    if sl.contains("<collada") {
                        return (Kind::Model3D, "DAE");
                    }
                    if s.starts_with("ply\n") || s.starts_with("ply\r\n") {
                        return (Kind::Model3D, "PLY");
                    }
                    if s.starts_with("OFF\n") || s.starts_with("OFF\r\n") {
                        return (Kind::Model3D, "OFF");
                    }
                    if sl.starts_with("solid ") && bytes.len() > 80 {
                        return (Kind::Print3D, "STL");
                    }
                    if sl.contains("<!doctype html") || sl.contains("<html") {
                        return (Kind::Web, "HTML");
                    }
                }
                if !head.contains(&0) {
                    return (Kind::Text, "TXT");
                }
            }
            (Kind::Generic, "FILE")
        }
    }
}

fn sniff_zip_kind(bytes: &[u8]) -> Option<(Kind, &'static str)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let limit = zip.len().min(64);
    for i in 0..limit {
        if let Ok(entry) = zip.by_index(i) {
            let n = entry.name();
            if n == "word/document.xml" {
                return Some((Kind::WordDoc, "DOCX"));
            }
            if n.starts_with("ppt/slides/") {
                return Some((Kind::PowerPoint, "PPTX"));
            }
            if n.starts_with("xl/worksheets/") {
                return Some((Kind::SpreadsheetXlsx, "XLSX"));
            }
            if n == "mergedimage.png" || n == "Thumbnails/thumbnail.png" {
                return Some((Kind::ZipImage, "IMG"));
            }
        }
    }
    if let Ok(mt) = zip.by_name("mimetype") {
        let mut s = String::new();
        let _ = mt.take(128).read_to_string(&mut s);
        let st = s.trim();
        if st.contains("opendocument.text") {
            return Some((Kind::OdtDoc, "ODT"));
        }
        if st.contains("opendocument.presentation") {
            return Some((Kind::OdpPresentation, "ODP"));
        }
        if st.contains("opendocument.spreadsheet") {
            return Some((Kind::SpreadsheetOds, "ODS"));
        }
    }
    None
}

fn style_for_kind(kind: Kind) -> ThumbStyle {
    match kind {
        Kind::Raster | Kind::Psd | Kind::ZipImage => ThumbStyle::PhotoLandscape,
        Kind::VectorSvg | Kind::VectorEps | Kind::VectorMeta => ThumbStyle::VectorSquare,
        Kind::WordDoc | Kind::OdtDoc | Kind::PowerPoint | Kind::OdpPresentation | Kind::Keynote => {
            ThumbStyle::OfficeLandscape
        }
        Kind::SpreadsheetXlsx | Kind::SpreadsheetOds | Kind::SpreadsheetCsv => {
            ThumbStyle::DataOctagon
        }
        Kind::Pdf => ThumbStyle::DocPortrait,
        Kind::Model3D => ThumbStyle::MeshHexagon,
        Kind::Cad => ThumbStyle::CadOctagon,
        Kind::Print3D => ThumbStyle::PrintDiamond,
        Kind::Audio => ThumbStyle::AudioVinyl,
        Kind::Video => ThumbStyle::VideoLandscape,
        Kind::Font => ThumbStyle::FontSquare,
        Kind::Archive => ThumbStyle::ArchiveFolder,
        Kind::Binary => ThumbStyle::BinaryHexagon,
        Kind::Web => ThumbStyle::WebBrowser,
        Kind::Text => ThumbStyle::CodeSquare,
        Kind::Generic => ThumbStyle::GenericDogEar,
    }
}

fn render_card(bytes: &[u8], ext: &str, dim: u32) -> Vec<u8> {
    let w = dim as usize;
    let h = dim as usize;
    let mut fb = vec![0u8; w * h * 4];
    let full_mask = vec![255u8; w * h];

    let (kind, fallback_badge) = classify(bytes, ext);
    let badge = if ext.is_empty() {
        fallback_badge.to_string()
    } else {
        let up = ext.to_ascii_uppercase();
        if up.len() > 6 { up[..6].to_string() } else { up }
    };

    match kind {
        Kind::Raster => {
            if let Some((iw, ih, src)) = decode_raster_bounded_ext(bytes, ext, dim) {
                render_frameless_image_with_play(&mut fb, w, h, &src, iw, ih, false);
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::Psd => {
            if let Some((iw, ih, src)) = decode_psd_thumbnail_bounded(bytes, dim) {
                render_frameless_image_with_play(&mut fb, w, h, &src, iw, ih, false);
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::ZipImage => {
            if let Some((iw, ih, src)) = decode_zip_image_preview(bytes, dim) {
                render_frameless_image_with_play(&mut fb, w, h, &src, iw, ih, false);
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::VectorSvg => {
            if let Some((iw, ih, src)) = decode_svg_bounded(bytes, dim) {
                // Frameless vector render directly on transparent background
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
                    &src,
                    iw,
                    ih,
                    false,
                );
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::VectorMeta => {
            let bytes_owned = bytes.to_vec();
            if let Ok(Ok(svg_bytes)) = std::panic::catch_unwind(move || {
                emf_core::converter::convert_to_svg(bytes_owned.as_slice())
            }) {
                if let Some((iw, ih, src)) = decode_svg_bounded(&svg_bytes, dim) {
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
                        &src,
                        iw,
                        ih,
                        false,
                    );
                    return fb;
                }
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::VectorEps => {
            if let Some((iw, ih, src)) = decode_eps_thumbnail_bounded(bytes, dim) {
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
                    &src,
                    iw,
                    ih,
                    false,
                );
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::Model3D | Kind::Print3D => {
            let pad = (w / 32).max(2);
            let vw = w.saturating_sub(pad * 2).max(16);
            let vh = h.saturating_sub(pad * 2).max(16);
            if let Some(m_fb) = mesh::render_mesh_thumbnail(bytes, ext, vw, vh) {
                blit_rgba_masked(&mut fb, &full_mask, w, h, pad, pad, &m_fb, vw, vh);
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::Cad => {
            let pad = (w / 32).max(2);
            let vw = w.saturating_sub(pad * 2).max(16);
            let vh = h.saturating_sub(pad * 2).max(16);
            if let Some(c_fb) = cad::render_cad_thumbnail(bytes, ext, vw, vh) {
                blit_rgba_masked(&mut fb, &full_mask, w, h, pad, pad, &c_fb, vw, vh);
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::Pdf => {
            if let Some((pw, ph, rgba)) = render_pdf_page0(bytes, dim.max(256) as f32 * 1.25) {
                draw_clean_white_media_page(&mut fb, w, h, &rgba, pw, ph);
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::WordDoc | Kind::OdtDoc | Kind::PowerPoint | Kind::OdpPresentation | Kind::Keynote => {
            let pad = (w / 28).max(3);
            let vw = w.saturating_sub(pad * 2).max(16);
            let vh = h.saturating_sub(pad * 2).max(16);
            if try_render_office(bytes, kind, &mut fb, &full_mask, w, h, pad, pad, vw, vh) {
                return fb;
            }
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
        Kind::SpreadsheetXlsx | Kind::SpreadsheetOds | Kind::SpreadsheetCsv => {
            let pad = (w / 32).max(2);
            let vw = w.saturating_sub(pad * 2).max(16);
            let vh = h.saturating_sub(pad * 2).max(16);
            if try_render_spreadsheet(bytes, kind, ext, &mut fb, &full_mask, w, h, pad, pad, vw, vh) {
                return fb;
            }
            // Fallback clean A-C / 1-5 white spreadsheet grid
            let empty_grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
            draw_spreadsheet_corner_masked(&mut fb, &full_mask, w, h, pad, pad, vw, vh, &empty_grid);
        }
        Kind::Text | Kind::Web => {
            let text = decode_text_head(bytes, 4096);
            draw_clean_text_page(&mut fb, w, h, &text, &badge);
        }
        Kind::Audio => {
            draw_clean_cd_disc(&mut fb, w, h);
        }
        Kind::Video => {
            draw_clean_video_fallback(&mut fb, w, h);
        }
        Kind::Font => {
            if !draw_real_font_card(&mut fb, w, h, bytes, &badge) {
                draw_clean_font_card(&mut fb, w, h);
            }
        }
        Kind::Archive => {
            draw_clean_archive_folder(&mut fb, w, h, &badge);
        }
        Kind::Binary => {
            draw_clean_binary_card(&mut fb, w, h, bytes, &badge);
        }
        Kind::Generic => {
            draw_clean_generic_page(&mut fb, w, h, &badge);
        }
    }

    fb
}

/// Renders a clean frameless image (with subtle rounded corners) and optional centered play button.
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

    blit_scaled(fb, &mask, w, h, ox, oy, dw, dh, ox as isize, oy as isize, dw, dh, src, sw, sh);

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
    blit_scaled(fb, &mask, w, h, ox, oy, dw, dh, ox as isize, oy as isize, dw, dh, src, sw, sh);
}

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
            // Metallic silver base + soft diagonal prismatic CD reflection
            let sheen = ((angle * 2.0 - 0.8).cos() * 0.5 + 0.5).powf(2.2);
            let spec_r = (angle * 2.0 - 0.4).cos().max(0.0).powf(3.0);
            let spec_g = (angle * 2.0 - 0.9).cos().max(0.0).powf(3.0);
            let spec_b = (angle * 2.0 - 1.4).cos().max(0.0).powf(3.0);

            let (r, g, b, alpha) = if dist < hub_r {
                // Translucent polycarbonate clamping hub ring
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

            // Subtle crisp outer rim & spindle hole rim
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
    let sfnt: &[u8] = if raw.starts_with(b"wOFF") {
        let Some(dec) = decode_woff1_to_sfnt(raw) else {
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
                gids.push((gid, adv));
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
            .map(|(g, _)| eff_gm.advance_width(*g).unwrap_or(eff_size * 0.5))
            .sum();
        let mut pen_x = center_x - eff_w * 0.5;
        let mut pb = resvg::tiny_skia::PathBuilder::new();
        let mut any_outline = false;
        for (gid, _) in gids {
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
    let drew_hero = draw_text_line(
        &mut pm,
        "Aa",
        big_px,
        cx,
        big_base,
        resvg::tiny_skia::Color::from_rgba8(0x0F, 0x17, 0x2A, 255),
    );
    if !drew_hero {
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

    // Unpremultiply tiny-skia overlay and composite onto card inside rounded mask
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

    // Subtle divider + real font family name (or extension fallback) at bottom of card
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

fn decode_woff1_to_sfnt(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() < 44 || !raw.starts_with(b"wOFF") {
        return None;
    }
    let flavor = &raw[4..8];
    let num_tables = u16::from_be_bytes([raw[12], raw[13]]) as usize;
    if num_tables == 0 || num_tables > 64 || 44 + num_tables * 20 > raw.len() {
        return None;
    }
    struct Entry {
        tag: [u8; 4],
        offset: usize,
        comp_len: usize,
        orig_len: usize,
        checksum: u32,
    }
    let mut entries = Vec::with_capacity(num_tables);
    let mut total_out = 12usize.saturating_add(num_tables * 16);
    for i in 0..num_tables {
        let p = 44 + i * 20;
        let tag = [raw[p], raw[p + 1], raw[p + 2], raw[p + 3]];
        let offset = u32::from_be_bytes([raw[p + 4], raw[p + 5], raw[p + 6], raw[p + 7]]) as usize;
        let comp_len = u32::from_be_bytes([raw[p + 8], raw[p + 9], raw[p + 10], raw[p + 11]]) as usize;
        let orig_len = u32::from_be_bytes([raw[p + 12], raw[p + 13], raw[p + 14], raw[p + 15]]) as usize;
        let checksum = u32::from_be_bytes([raw[p + 16], raw[p + 17], raw[p + 18], raw[p + 19]]);
        if offset.checked_add(comp_len)? > raw.len() || orig_len > 32 * 1024 * 1024 {
            return None;
        }
        total_out = total_out.saturating_add((orig_len + 3) & !3);
        if total_out > 32 * 1024 * 1024 {
            return None;
        }
        entries.push(Entry { tag, offset, comp_len, orig_len, checksum });
    }
    let mut sfnt = vec![0u8; 12 + num_tables * 16];
    sfnt[0..4].copy_from_slice(flavor);
    sfnt[4..6].copy_from_slice(&(num_tables as u16).to_be_bytes());
    let mut entry_sel = 0u16;
    let mut max_p2 = 1u16;
    while (max_p2 as usize) * 2 <= num_tables {
        max_p2 *= 2;
        entry_sel += 1;
    }
    let search_range = max_p2 * 16;
    let range_shift = (num_tables as u16) * 16 - search_range;
    sfnt[6..8].copy_from_slice(&search_range.to_be_bytes());
    sfnt[8..10].copy_from_slice(&entry_sel.to_be_bytes());
    sfnt[10..12].copy_from_slice(&range_shift.to_be_bytes());

    for (i, e) in entries.iter().enumerate() {
        let data = &raw[e.offset..e.offset + e.comp_len];
        let table_bytes = if e.comp_len < e.orig_len {
            let mut dec = flate2::read::ZlibDecoder::new(data).take(e.orig_len as u64 + 1);
            let mut buf = Vec::with_capacity(e.orig_len);
            dec.read_to_end(&mut buf).ok()?;
            if buf.len() != e.orig_len {
                return None;
            }
            buf
        } else {
            data.to_vec()
        };
        let dst_off = sfnt.len();
        sfnt.extend_from_slice(&table_bytes);
        while sfnt.len() % 4 != 0 {
            sfnt.push(0);
        }
        let dir = 12 + i * 16;
        sfnt[dir..dir + 4].copy_from_slice(&e.tag);
        sfnt[dir + 4..dir + 8].copy_from_slice(&e.checksum.to_be_bytes());
        sfnt[dir + 8..dir + 12].copy_from_slice(&(dst_off as u32).to_be_bytes());
        sfnt[dir + 12..dir + 16].copy_from_slice(&(e.orig_len as u32).to_be_bytes());
    }
    Some(sfnt)
}

fn draw_clean_font_card(fb: &mut [u8], w: usize, h: usize) {
    let side = ((w.min(h) as f32) * 0.86).round() as usize;
    let ox = (w - side) / 2;
    let oy = (h - side) / 2;
    let rad = (side as f32 * 0.055).clamp(3.0, 10.0);
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, side, side, rad, [0xFF, 0xFF, 0xFF, 255], [0xD4, 0xDA, 0xE3, 255]);

    let big_scale = (side / 28).clamp(3, 8);
    let tw = 11 * big_scale; // 'A' (5) + gap (1) + 'a' (5)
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

    // Top-left folder tab
    let tab_w = (dw as f32 * 0.40).round() as usize;
    let tab_h = (dh as f32 * 0.22).round() as usize;
    let _ = fill_clean_card_rect(fb, w, h, ox, oy.saturating_sub(tab_h / 2), tab_w, tab_h, rad * 0.8, [0xE8, 0xC2, 0x6A, 255], [0xC9, 0xA0, 0x45, 255]);

    // Main folder body
    let mask = fill_clean_card_rect(fb, w, h, ox, oy, dw, dh, rad, [0xF6, 0xDA, 0x8E, 255], [0xD1, 0xAA, 0x4E, 255]);

    // Clean vertical zipper strip down center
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

    // Subtle extension label at bottom-left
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

    // Subtle light header bar
    let bar_h = (dh / 6).max(12);
    fill_rect_masked(fb, &mask, w, h, ox, oy, dw, bar_h, [0xE2, 0xE8, 0xF0, 255]);
    draw_hline_masked(fb, &mask, w, h, ox, ox + dw, oy + bar_h, [0xCB, 0xD5, 0xE1, 255]);
    draw_text_5x7_masked(fb, &mask, w, h, ox + 10, oy + bar_h.saturating_sub(7) / 2, badge, [0x33, 0x41, 0x55, 255], 1);

    // Clean monospace hex preview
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

fn render_pdf_page0(bytes: &[u8], max_side: f32) -> Option<(usize, usize, Vec<u8>)> {
    if bytes.is_empty() || bytes.len() > MAX_STREAM_BYTES {
        return None;
    }
    let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec()).ok()?;
    let pages = pdf.pages();
    let page = pages.first()?;
    let (pt_w, pt_h) = page.render_dimensions();
    let max_pt = pt_w.max(pt_h).max(1.0);
    let scale = (max_side / max_pt).clamp(0.25, 2.0);
    let cache = hayro::RenderCache::new();
    let pixmap = hayro::render(
        page,
        &cache,
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    let w = pixmap.width() as usize;
    let h = pixmap.height() as usize;
    if w == 0 || h == 0 {
        return None;
    }
    let mut rgba = pixmap.data_as_u8_slice().to_vec();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
    Some((w, h, rgba))
}

fn blit_rgba_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, dx: usize, dy: usize, src: &[u8], sw: usize, sh: usize) {
    for y in 0..sh {
        let ty = dy + y;
        if ty >= h { break; }
        for x in 0..sw {
            let tx = dx + x;
            if tx >= w { continue; }
            let ma = mask[ty * w + tx] as u32;
            if ma == 0 { continue; }
            let si = (y * sw + x) * 4;
            if si + 3 >= src.len() { continue; }
            let sa = ((src[si + 3] as u32 * ma) / 255) as u8;
            if sa > 0 { blend_px(fb, w, tx, ty, [src[si], src[si + 1], src[si + 2], sa]); }
        }
    }
}

fn decode_text_head(bytes: &[u8], limit: usize) -> String {
    let slice = &bytes[..bytes.len().min(limit)];
    if slice.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = slice[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if slice.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = slice[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let clean = slice.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(slice);
    String::from_utf8_lossy(clean).into_owned()
}

#[inline]
fn tonemap_linear_to_srgb_u8(v: f32) -> u8 {
    let x = v.max(0.0);
    // ACES filmic approximation + sRGB gamma encode for vibrant HDR/EXR thumbnails.
    let mapped = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    let c = mapped.clamp(0.0, 1.0);
    let srgb = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn decode_raster_bounded(bytes: &[u8], dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    decode_raster_bounded_ext(bytes, "", dim)
}

fn decode_raster_bounded_ext(bytes: &[u8], ext: &str, dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()
        .filter(|r| r.format().is_some())
        .or_else(|| {
            let fmt = image::ImageFormat::from_extension(ext)?;
            Some(image::ImageReader::with_format(Cursor::new(bytes), fmt))
        })?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_RASTER_DIM);
    limits.max_image_height = Some(MAX_RASTER_DIM);
    limits.max_alloc = Some(MAX_RASTER_ALLOC);
    reader.limits(limits);

    let dyn_img = reader.decode().ok()?;
    let max_side = dim.max(256);
    let scaled = if dyn_img.width() > max_side || dyn_img.height() > max_side {
        dyn_img.thumbnail(max_side, max_side)
    } else {
        dyn_img
    };
    match scaled {
        image::DynamicImage::ImageRgb32F(buf) => {
            let (iw, ih) = buf.dimensions();
            if iw == 0 || ih == 0 {
                return None;
            }
            let mut out = Vec::with_capacity((iw as usize) * (ih as usize) * 4);
            for p in buf.pixels() {
                out.push(tonemap_linear_to_srgb_u8(p[0]));
                out.push(tonemap_linear_to_srgb_u8(p[1]));
                out.push(tonemap_linear_to_srgb_u8(p[2]));
                out.push(255);
            }
            Some((iw as usize, ih as usize, out))
        }
        image::DynamicImage::ImageRgba32F(buf) => {
            let (iw, ih) = buf.dimensions();
            if iw == 0 || ih == 0 {
                return None;
            }
            let mut out = Vec::with_capacity((iw as usize) * (ih as usize) * 4);
            for p in buf.pixels() {
                out.push(tonemap_linear_to_srgb_u8(p[0]));
                out.push(tonemap_linear_to_srgb_u8(p[1]));
                out.push(tonemap_linear_to_srgb_u8(p[2]));
                out.push((p[3].clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            Some((iw as usize, ih as usize, out))
        }
        other => {
            let rgba = other.to_rgba8();
            let (iw, ih) = rgba.dimensions();
            if iw == 0 || ih == 0 {
                return None;
            }
            Some((iw as usize, ih as usize, rgba.into_raw()))
        }
    }
}

fn decode_psd_thumbnail_bounded(bytes: &[u8], dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    if bytes.len() < 34 || !bytes.starts_with(b"8BPS") {
        return None;
    }
    let color_mode_len = u32::from_be_bytes([bytes[26], bytes[27], bytes[28], bytes[29]]) as usize;
    let ir_start = 30usize.checked_add(color_mode_len)?;
    if ir_start + 4 > bytes.len() {
        return None;
    }
    let ir_len = u32::from_be_bytes([
        bytes[ir_start], bytes[ir_start + 1], bytes[ir_start + 2], bytes[ir_start + 3],
    ]) as usize;
    let mut cur = ir_start + 4;
    let ir_end = cur.saturating_add(ir_len).min(bytes.len());
    while cur + 12 <= ir_end {
        if &bytes[cur..cur + 4] != b"8BIM" {
            break;
        }
        let res_id = u16::from_be_bytes([bytes[cur + 4], bytes[cur + 5]]);
        cur += 6;
        let name_len = bytes[cur] as usize;
        cur += 1 + name_len;
        if (1 + name_len) % 2 != 0 {
            cur += 1;
        }
        if cur + 4 > ir_end {
            break;
        }
        let data_len = u32::from_be_bytes([bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3]]) as usize;
        cur += 4;
        if cur + data_len > ir_end {
            break;
        }
        // Resource 0x040C (PS 5.0+ JPEG) or 0x0409 (PS 4.0 thumbnail) — 28-byte header precedes JPEG stream.
        if (res_id == 0x040C || res_id == 0x0409) && data_len > 28 {
            let jpeg = &bytes[cur + 28..cur + data_len];
            if jpeg.starts_with(&[0xFF, 0xD8]) {
                if let Some(res) = decode_raster_bounded(jpeg, dim) {
                    return Some(res);
                }
            }
        }
        cur += data_len + (data_len % 2);
    }
    None
}

fn decode_zip_image_preview(bytes: &[u8], dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    for name in [
        "mergedimage.png",
        "Thumbnails/thumbnail.png",
        "preview.png",
        "preview.jpg",
    ] {
        if let Ok(entry) = zip.by_name(name) {
            if entry.size() > 16 && entry.size() <= 16 * 1024 * 1024 {
                let mut buf = Vec::with_capacity(entry.size() as usize);
                if entry.take(16 * 1024 * 1024).read_to_end(&mut buf).is_ok() {
                    if let Some(res) = decode_raster_bounded(&buf, dim) {
                        return Some(res);
                    }
                }
            }
        }
    }
    None
}

fn decode_eps_thumbnail_bounded(bytes: &[u8], dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    // 1. PDF-compatible .ai / .eps -> render page 0 via hayro
    if bytes.starts_with(b"%PDF-") || bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        if let Some((pw, ph, rgba)) = render_pdf_page0(bytes, dim.max(256) as f32 * 1.25) {
            return Some((pw, ph, rgba));
        }
    }
    // 2. DOS Binary EPS (C5 D0 D3 C6) embedded TIFF preview
    if bytes.len() >= 30 && bytes[0..4] == [0xC5, 0xD0, 0xD3, 0xC6] {
        let tiff_off = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as usize;
        let tiff_len = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]) as usize;
        if tiff_len > 16 && tiff_off + tiff_len <= bytes.len() {
            if let Some(res) = decode_raster_bounded(&bytes[tiff_off..tiff_off + tiff_len], dim) {
                return Some(res);
            }
        }
    }
    None
}

fn decode_svg_bounded(bytes: &[u8], dim: u32) -> Option<(usize, usize, Vec<u8>)> {
    if bytes.len() > MAX_SVG_BYTES {
        return None;
    }
    let svg_buf: Vec<u8>;
    let svg_slice = if bytes.len() >= 2 && bytes[0] == 0x1F && bytes[1] == 0x8B {
        let mut out = Vec::new();
        GzDecoder::new(Cursor::new(bytes))
            .take(MAX_SVGZ_OUT_BYTES)
            .read_to_end(&mut out)
            .ok()?;
        svg_buf = out;
        &svg_buf
    } else {
        bytes
    };

    // Never call load_system_fonts() inside Explorer thumbnailing.
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg_slice, &opt).ok()?;
    let sz = tree.size();
    let base_w = sz.width().max(1.0);
    let base_h = sz.height().max(1.0);
    let max_side = dim.max(256) as f32;
    let scale = max_side / base_w.max(base_h);
    let rw = ((base_w * scale).ceil() as u32).clamp(1, 512);
    let rh = ((base_h * scale).ceil() as u32).clamp(1, 512);

    let mut pixmap = resvg::tiny_skia::Pixmap::new(rw, rh)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(rw as f32 / base_w, rh as f32 / base_h),
        &mut pixmap.as_mut(),
    );

    // Unpremultiply tiny-skia premultiplied RGBA so blit_masked blends accurately.
    let mut out = pixmap.data().to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
    Some((rw as usize, rh as usize, out))
}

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

// =========================================================================
// OFFICE (DOCS / POWERPOINT) & SPREADSHEET LIVE PREVIEWS
// =========================================================================

#[allow(clippy::too_many_arguments)]
fn try_render_office(
    bytes: &[u8],
    kind: Kind,
    fb: &mut [u8],
    mask: &[u8],
    w: usize,
    h: usize,
    vx: usize,
    vy: usize,
    vw: usize,
    vh: usize,
) -> bool {
    let is_portrait = matches!(kind, Kind::WordDoc | Kind::OdtDoc);
    let is_zip = bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) || bytes.starts_with(&[0x50, 0x4B, 0x05, 0x06]);

    // 1. Embedded preview thumbnail generated by Word / PowerPoint / LibreOffice / Keynote
    if is_zip {
        let cands: &[&str] = match kind {
            Kind::PowerPoint | Kind::WordDoc => &[
                "docProps/thumbnail.jpeg",
                "docProps/thumbnail.jpg",
                "docProps/thumbnail.png",
                "QuickLook/Thumbnail.jpg",
                "QuickLook/Preview.pdf",
                "preview.jpg",
            ],
            Kind::OdpPresentation | Kind::OdtDoc => &["Thumbnails/thumbnail.png", "Thumbnails/thumbnail.jpg"],
            Kind::Keynote => &["preview.jpg", "QuickLook/Thumbnail.jpg", "QuickLook/Preview.pdf"],
            _ => &[],
        };
        if try_render_embedded_zip_thumb(bytes, cands, fb, mask, w, h, vx, vy, vw, vh, is_portrait) {
            return true;
        }
    }

    // 2. Pure-Rust XML page-1 / slide-1 preview
    match kind {
        Kind::PowerPoint => render_pptx_slide1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        Kind::OdpPresentation => render_odp_slide1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        Kind::WordDoc => render_docx_page1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        Kind::OdtDoc => render_odt_page1_xml(bytes, fb, mask, w, h, vx, vy, vw, vh),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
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
    let mut matched = None;
    for cand in candidates {
        for i in 0..zip.len() {
            if let Ok(entry) = zip.by_index(i) {
                if entry.name().eq_ignore_ascii_case(cand) {
                    matched = Some((i, entry.name().to_ascii_lowercase()));
                    break;
                }
            }
        }
        if matched.is_some() {
            break;
        }
    }
    let Some((idx, low_name)) = matched else {
        return false;
    };
    let Ok(entry) = zip.by_index(idx) else {
        return false;
    };
    let mut raw = Vec::new();
    if entry.take(MAX_EMBEDDED_THUMB_BYTES).read_to_end(&mut raw).is_err() || raw.is_empty() {
        return false;
    }
    let Some((iw, ih, rgba)) = (if low_name.ends_with(".pdf") {
        render_pdf_page0(&raw, 384.0)
    } else {
        decode_raster_bounded(&raw, 512)
    }) else {
        return false;
    };
    if iw < 32 || ih < 32 {
        return false;
    }
    let pad = (vw / 44).max(2);
    let ix = vx + pad;
    let iy = vy + pad / 2;
    let iw_box = vw.saturating_sub(pad * 2).max(16);
    let ih_box = vh.saturating_sub(pad).max(16);
    if is_portrait_doc && (ih as f32) > (iw as f32 * 1.12) {
        let sheet_w = ((iw_box as f32 * 0.92) as usize).max(16);
        let sheet_x = ix + (iw_box - sheet_w) / 2;
        fill_rect_masked(fb, mask, w, h, sheet_x, iy, sheet_w, ih_box, [0xFF, 0xFF, 0xFF, 255]);
        blit_top_width_fit_masked(fb, mask, w, h, sheet_x, iy, sheet_w, ih_box, &rgba, iw, ih);
        draw_rect_border_masked(fb, mask, w, h, sheet_x, iy, sheet_w, ih_box, [0xC7, 0xD0, 0xDC, 255]);
    } else {
        let scale = (iw_box as f32 / iw as f32).min(ih_box as f32 / ih as f32);
        let dw = ((iw as f32 * scale).round() as usize).max(1).min(iw_box);
        let dh = ((ih as f32 * scale).round() as usize).max(1).min(ih_box);
        let ox = ix + (iw_box - dw) / 2;
        let oy = iy + (ih_box - dh) / 2;
        fill_rect_masked(fb, mask, w, h, ox, oy, dw, dh, [0xFF, 0xFF, 0xFF, 255]);
        blit_masked(fb, mask, w, h, ox, oy, dw, dh, &rgba, iw, ih, false);
        draw_rect_border_masked(fb, mask, w, h, ox, oy, dw, dh, [0xC7, 0xD0, 0xDC, 255]);
    }
    true
}

fn decode_zip_image_rgba(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, path: &str) -> Option<(usize, usize, Vec<u8>)> {
    let entry = zip.by_name(path).ok()?;
    let mut raw = Vec::new();
    entry.take(MAX_EMBEDDED_THUMB_BYTES).read_to_end(&mut raw).ok()?;
    decode_raster_bounded(&raw, 256)
}

fn resolve_ooxml_rel(base_dir: &str, target: &str) -> String {
    let t = target.replace('\\', "/");
    if let Some(stripped) = t.strip_prefix('/') {
        return stripped.to_string();
    }
    let mut parts: Vec<&str> = base_dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in t.split('/') {
        if seg == ".." {
            parts.pop();
        } else if !seg.is_empty() && seg != "." {
            parts.push(seg);
        }
    }
    parts.join("/")
}

fn parse_rels_image_target(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    rels_path: &str,
    base_dir: &str,
    embed_ids: &[String],
) -> Option<String> {
    let mut xml = String::new();
    zip.by_name(rels_path).ok()?.take(256 * 1024).read_to_string(&mut xml).ok()?;
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut fallback = None;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Empty(e)) | Ok(quick_xml::events::Event::Start(e)) => {
                if e.local_name().as_ref() == b"Relationship" {
                    let (mut id, mut target, mut rtype) = (String::new(), String::new(), String::new());
                    for a in e.attributes().flatten() {
                        match a.key.as_ref() {
                            b"Id" => id = String::from_utf8_lossy(&a.value).into_owned(),
                            b"Target" => target = String::from_utf8_lossy(&a.value).into_owned(),
                            b"Type" => rtype = String::from_utf8_lossy(&a.value).into_owned(),
                            _ => {}
                        }
                    }
                    if rtype.to_ascii_lowercase().ends_with("/image") {
                        let res = resolve_ooxml_rel(base_dir, &target);
                        if embed_ids.is_empty() || embed_ids.iter().any(|eid| eid == &id) {
                            return Some(res);
                        }
                        if fallback.is_none() {
                            fallback = Some(res);
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    fallback
}

fn render_pptx_slide1_xml(bytes: &[u8], fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    let mut slides: Vec<(usize, String)> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .map(|n| {
            let num = n.trim_start_matches("ppt/slides/slide").trim_end_matches(".xml").parse().unwrap_or(9999);
            (num, n)
        })
        .collect();
    slides.sort_by_key(|(n, _)| *n);
    let Some((slide_num, slide_path)) = slides.into_iter().next() else { return false };

    let mut xml = String::new();
    if zip.by_name(&slide_path).ok().and_then(|f| f.take(MAX_XML_BYTES).read_to_string(&mut xml).ok()).is_none() {
        return false;
    }

    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut paragraphs = Vec::new();
    let mut cur_p = String::new();
    let (mut in_p, mut in_t, mut in_bg) = (false, false, false);
    let mut bg_rgb = None;
    let mut embed_ids = Vec::new();

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => match e.local_name().as_ref() {
                b"bg" => in_bg = true,
                b"p" => { in_p = true; cur_p.clear(); }
                b"t" if in_p => in_t = true,
                b"blip" if embed_ids.len() < 2 => {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"embed" {
                            embed_ids.push(String::from_utf8_lossy(&a.value).into_owned());
                        }
                    }
                }
                _ => {}
            },
            Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"srgbClr" && in_bg && bg_rgb.is_none() {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"val" {
                            bg_rgb = parse_hex_rgb(&String::from_utf8_lossy(&a.value));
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
                if let Ok(u) = t.unescape() { cur_p.push_str(&u); }
            }
            Ok(quick_xml::events::Event::End(e)) => match e.local_name().as_ref() {
                b"bg" => in_bg = false,
                b"t" => in_t = false,
                b"p" if in_p => {
                    in_p = false;
                    let tr = cur_p.trim().to_string();
                    if !tr.is_empty() && paragraphs.len() < 10 { paragraphs.push(tr); }
                }
                _ => {}
            },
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
    let blocks: Vec<(bool, String)> = paragraphs.into_iter().enumerate().map(|(i, s)| (i == 0, s)).collect();
    draw_page_or_slide_preview(fb, mask, w, h, vx, vy, vw, vh, false, bg_rgb.unwrap_or([0xF8, 0xFA, 0xFC]), [0xD2, 0x47, 0x26], &blocks, img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())));
    true
}

fn render_odp_slide1_xml(bytes: &[u8], fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    let mut xml = String::new();
    if zip.by_name("content.xml").ok().and_then(|f| f.take(MAX_XML_BYTES).read_to_string(&mut xml).ok()).is_none() {
        return false;
    }
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let (mut in_page, mut in_text) = (false, false);
    let mut cur = String::new();
    let mut blocks = Vec::new();
    let mut img_href = None;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"page" { in_page = true; }
                else if in_page && (n.as_ref() == b"p" || n.as_ref() == b"h") { in_text = true; cur.clear(); }
                else if in_page && n.as_ref() == b"image" && img_href.is_none() {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"href" { img_href = Some(String::from_utf8_lossy(&a.value).into_owned()); }
                    }
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                if in_page && e.local_name().as_ref() == b"image" && img_href.is_none() {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"href" { img_href = Some(String::from_utf8_lossy(&a.value).into_owned()); }
                    }
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_text => {
                if let Ok(u) = t.unescape() { cur.push_str(&u); }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if in_text && (n.as_ref() == b"p" || n.as_ref() == b"h") {
                    in_text = false;
                    let tr = cur.trim().to_string();
                    if !tr.is_empty() && blocks.len() < 10 { blocks.push((blocks.is_empty(), tr)); }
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
    if blocks.is_empty() && img.is_none() { return false; }
    draw_page_or_slide_preview(fb, mask, w, h, vx, vy, vw, vh, false, [0xF8, 0xFA, 0xFC], [0xD2, 0x47, 0x26], &blocks, img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())));
    true
}

fn render_docx_page1_xml(bytes: &[u8], fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    let mut xml = String::new();
    if zip.by_name("word/document.xml").ok().and_then(|f| f.take(MAX_XML_BYTES).read_to_string(&mut xml).ok()).is_none() {
        return false;
    }
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut blocks = Vec::new();
    let (mut in_p, mut in_t, mut cur_heading) = (false, false, false);
    let mut cur_p = String::new();
    let mut embed_ids = Vec::new();
    let mut seen_p = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => match e.local_name().as_ref() {
                b"p" => { in_p = true; cur_heading = false; cur_p.clear(); }
                b"pStyle" if in_p => {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"val" {
                            let v = String::from_utf8_lossy(&a.value).to_ascii_lowercase();
                            if v.contains("heading") || v.contains("title") { cur_heading = true; }
                        }
                    }
                }
                b"t" if in_p => in_t = true,
                b"blip" if embed_ids.len() < 2 => {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"embed" { embed_ids.push(String::from_utf8_lossy(&a.value).into_owned()); }
                    }
                }
                _ => {}
            },
            Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"pStyle" && in_p {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"val" {
                            let v = String::from_utf8_lossy(&a.value).to_ascii_lowercase();
                            if v.contains("heading") || v.contains("title") { cur_heading = true; }
                        }
                    }
                } else if n.as_ref() == b"blip" && embed_ids.len() < 2 {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"embed" { embed_ids.push(String::from_utf8_lossy(&a.value).into_owned()); }
                    }
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_t => {
                if let Ok(u) = t.unescape() { cur_p.push_str(&u); }
            }
            Ok(quick_xml::events::Event::End(e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"p" if in_p => {
                    in_p = false;
                    seen_p += 1;
                    let tr = cur_p.trim().to_string();
                    if !tr.is_empty() {
                        let is_h = cur_heading || (blocks.is_empty() && tr.len() < 80 && !tr.ends_with('.'));
                        blocks.push((is_h, tr));
                    }
                    if blocks.len() >= 10 || seen_p >= 24 { break; }
                }
                _ => {}
            },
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
    if blocks.is_empty() && img.is_none() { return false; }
    draw_page_or_slide_preview(fb, mask, w, h, vx, vy, vw, vh, true, [0xFF, 0xFF, 0xFF], [0x2B, 0x57, 0x9A], &blocks, img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())));
    true
}

fn render_odt_page1_xml(bytes: &[u8], fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize) -> bool {
    let is_zip = bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]);
    let mut xml = String::new();
    let img = if is_zip {
        let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
        if zip.by_name("content.xml").ok().and_then(|f| f.take(MAX_XML_BYTES).read_to_string(&mut xml).ok()).is_none() {
            return false;
        }
        extract_first_odt_img(&xml).and_then(|p| decode_zip_image_rgba(&mut zip, &p))
    } else {
        xml = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_XML_BYTES as usize)]).into_owned();
        None
    };
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let (mut in_text, mut is_h) = (false, false);
    let mut cur = String::new();
    let mut blocks = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"h" { in_text = true; is_h = true; cur.clear(); }
                else if n.as_ref() == b"p" { in_text = true; is_h = false; cur.clear(); }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_text => {
                if let Ok(u) = t.unescape() { cur.push_str(&u); }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if in_text && (n.as_ref() == b"h" || n.as_ref() == b"p") {
                    in_text = false;
                    let tr = cur.trim().to_string();
                    if !tr.is_empty() {
                        blocks.push((is_h || (blocks.is_empty() && tr.len() < 80), tr));
                        if blocks.len() >= 10 { break; }
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    if blocks.is_empty() && img.is_none() { return false; }
    draw_page_or_slide_preview(fb, mask, w, h, vx, vy, vw, vh, true, [0xFF, 0xFF, 0xFF], [0x2B, 0x57, 0x9A], &blocks, img.as_ref().map(|(iw, ih, d)| (*iw, *ih, d.as_slice())));
    true
}

fn extract_first_odt_img(xml: &str) -> Option<String> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut seen = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Empty(e)) | Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"p" || n.as_ref() == b"h" {
                    seen += 1;
                    if seen > 16 { return None; }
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

#[derive(Clone, Default)]
struct ThumbCell {
    text: String,
    bg: Option<[u8; 3]>,
    is_num: bool,
}

#[allow(clippy::too_many_arguments)]
fn try_render_spreadsheet(bytes: &[u8], kind: Kind, ext: &str, fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize) -> bool {
    let rows = match kind {
        Kind::SpreadsheetXlsx => extract_xlsx_top_left(bytes),
        Kind::SpreadsheetOds => extract_ods_top_left(bytes),
        Kind::SpreadsheetCsv => extract_delimited_top_left(bytes, ext),
        _ => None,
    };
    if let Some(grid) = rows {
        if grid.iter().any(|r| r.iter().any(|c| !c.text.trim().is_empty() || c.bg.is_some())) {
            draw_spreadsheet_corner_masked(fb, mask, w, h, vx, vy, vw, vh, &grid);
            return true;
        }
    }
    false
}

fn parse_xlsx_fill_table(zip: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Vec<Option<[u8; 3]>> {
    let Ok(entry) = zip.by_name("xl/styles.xml") else { return Vec::new() };
    if entry.size() > 512 * 1024 { return Vec::new(); }
    let mut xml = String::new();
    if entry.take(512 * 1024).read_to_string(&mut xml).is_err() { return Vec::new(); }
    let (mut fills, mut xfs) = (Vec::<Option<[u8; 3]>>::new(), Vec::<Option<[u8; 3]>>::new());
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let (mut section, mut in_pat, mut cur_fill) = (0u8, false, None::<[u8; 3]>);
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => match e.local_name().as_ref() {
                b"fills" => section = 1,
                b"cellXfs" => section = 2,
                b"fill" if section == 1 => cur_fill = None,
                b"patternFill" if section == 1 => {
                    in_pat = true;
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"patternType" && (a.value.as_ref() == b"none" || a.value.as_ref() == b"gray125") {
                            in_pat = false;
                        }
                    }
                }
                b"xf" if section == 2 => {
                    let mut fid = 0usize;
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"fillId" { fid = String::from_utf8_lossy(&a.value).parse().unwrap_or(0); }
                    }
                    xfs.push(fills.get(fid).copied().flatten());
                }
                _ => {}
            },
            Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"fgColor" && section == 1 && in_pat {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"rgb" { cur_fill = parse_hex_rgb(&String::from_utf8_lossy(&a.value)); }
                    }
                } else if n.as_ref() == b"xf" && section == 2 {
                    let mut fid = 0usize;
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"fillId" { fid = String::from_utf8_lossy(&a.value).parse().unwrap_or(0); }
                    }
                    xfs.push(fills.get(fid).copied().flatten());
                }
            }
            Ok(quick_xml::events::Event::End(e)) => match e.local_name().as_ref() {
                b"fills" | b"cellXfs" => section = 0,
                b"patternFill" if section == 1 => in_pat = false,
                b"fill" if section == 1 => fills.push(cur_fill),
                _ => {}
            },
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
        .map(|n| (n.trim_start_matches("xl/worksheets/sheet").trim_end_matches(".xml").parse().unwrap_or(9999), n))
        .collect();
    ws_paths.sort_by_key(|(n, _)| *n);
    let (_, ws_path) = ws_paths.into_iter().next()?;

    let mut grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
    let mut needed_ss = Vec::new();
    let mut needed_set = HashSet::new();
    {
        let ws = zip.by_name(&ws_path).ok()?;
        let mut r = quick_xml::Reader::from_reader(std::io::BufReader::new(ws.take(MAX_XML_BYTES)));
        let mut buf = Vec::new();
        let (mut cur_row, mut cur_col, mut next_col) = (0usize, 0usize, 0usize);
        let (mut cell_t, mut cell_s, mut in_v, mut val, mut saw_row) = (String::new(), None::<usize>, false, String::new(), false);
        loop {
            match r.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Start(e)) => match e.local_name().as_ref() {
                    b"row" => {
                        next_col = 0;
                        let mut er = None;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"r" { er = String::from_utf8_lossy(&a.value).parse::<usize>().ok(); }
                        }
                        cur_row = er.map(|v| v.saturating_sub(1)).unwrap_or(if saw_row { cur_row + 1 } else { 0 });
                        saw_row = true;
                        if cur_row >= SHEET_PREVIEW_ROWS { break; }
                    }
                    b"c" => {
                        cell_t.clear(); cell_s = None; val.clear(); cur_col = next_col;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"r" => if let Some((rr, cc)) = parse_cell_ref(&String::from_utf8_lossy(&a.value)) { cur_row = rr; cur_col = cc; },
                                b"t" => cell_t = String::from_utf8_lossy(&a.value).into_owned(),
                                b"s" => cell_s = String::from_utf8_lossy(&a.value).parse().ok(),
                                _ => {}
                            }
                        }
                        next_col = cur_col + 1;
                    }
                    b"v" | b"t" if cur_row < SHEET_PREVIEW_ROWS && cur_col < SHEET_PREVIEW_COLS => { in_v = true; val.clear(); }
                    _ => {}
                },
                Ok(quick_xml::events::Event::Empty(e)) if e.local_name().as_ref() == b"c" => {
                    let (mut col_i, mut row_i, mut si) = (next_col, cur_row, None::<usize>);
                    for a in e.attributes().flatten() {
                        match a.key.as_ref() {
                            b"r" => if let Some((rr, cc)) = parse_cell_ref(&String::from_utf8_lossy(&a.value)) { row_i = rr; col_i = cc; },
                            b"s" => si = String::from_utf8_lossy(&a.value).parse().ok(),
                            _ => {}
                        }
                    }
                    next_col = col_i + 1;
                    if row_i < SHEET_PREVIEW_ROWS && col_i < SHEET_PREVIEW_COLS {
                        if let Some(bg) = si.and_then(|i| fill_xfs.get(i).copied().flatten()) { grid[row_i][col_i].bg = Some(bg); }
                    }
                }
                Ok(quick_xml::events::Event::Text(t)) if in_v => { if let Ok(u) = t.unescape() { val.push_str(&u); } }
                Ok(quick_xml::events::Event::End(e)) => match e.local_name().as_ref() {
                    b"v" | b"t" => in_v = false,
                    b"c" if cur_row < SHEET_PREVIEW_ROWS && cur_col < SHEET_PREVIEW_COLS => {
                        let bg = cell_s.and_then(|i| fill_xfs.get(i).copied().flatten());
                        if cell_t == "s" {
                            if let Ok(idx) = val.trim().parse::<usize>() { needed_ss.push((cur_row, cur_col, idx)); needed_set.insert(idx); }
                            grid[cur_row][cur_col].bg = bg;
                        } else {
                            let resolved = if cell_t == "b" { if val.trim() == "1" { "TRUE" } else { "FALSE" }.to_string() } else { val.trim().to_string() };
                            let is_num = !matches!(cell_t.as_str(), "inlineStr" | "str" | "b") && looks_numeric(&resolved);
                            grid[cur_row][cur_col] = ThumbCell { text: resolved, bg, is_num };
                        }
                    }
                    _ => {}
                },
                Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
    }

    if let Some(&max_needed) = needed_set.iter().max() {
        if let Ok(ss) = zip.by_name("xl/sharedStrings.xml") {
            let mut r = quick_xml::Reader::from_reader(std::io::BufReader::new(ss.take(MAX_SHARED_STRINGS_BYTES)));
            let mut buf = Vec::new();
            let (mut si_idx, mut in_si, mut in_t, mut cur) = (0usize, false, false, String::new());
            let mut resolved = HashMap::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(quick_xml::events::Event::Start(e)) => {
                        let n = e.local_name();
                        if n.as_ref() == b"si" { in_si = true; cur.clear(); }
                        else if in_si && n.as_ref() == b"t" && needed_set.contains(&si_idx) { in_t = true; }
                    }
                    Ok(quick_xml::events::Event::Text(t)) if in_t => { if let Ok(u) = t.unescape() { cur.push_str(&u); } }
                    Ok(quick_xml::events::Event::End(e)) => {
                        let n = e.local_name();
                        if n.as_ref() == b"t" { in_t = false; }
                        else if n.as_ref() == b"si" {
                            in_si = false;
                            if needed_set.contains(&si_idx) { resolved.insert(si_idx, cur.trim().to_string()); }
                            si_idx += 1;
                            if si_idx > max_needed { break; }
                        }
                    }
                    Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                    _ => {}
                }
                buf.clear();
            }
            for (rr, cc, idx) in needed_ss {
                if let Some(txt) = resolved.get(&idx) { grid[rr][cc].text = txt.clone(); grid[rr][cc].is_num = false; }
            }
        }
    }
    Some(grid)
}

fn extract_ods_top_left(bytes: &[u8]) -> Option<Vec<Vec<ThumbCell>>> {
    let xml = if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
        let mut s = String::new();
        zip.by_name("content.xml").ok()?.take(MAX_XML_BYTES).read_to_string(&mut s).ok()?;
        s
    } else {
        String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_XML_BYTES as usize)]).into_owned()
    };
    let mut grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let (mut in_table, mut cur_row, mut cur_col, mut r_rep, mut c_rep) = (false, 0usize, 0usize, 1usize, 1usize);
    let (mut in_cell, mut in_p, mut cell_txt) = (false, false, String::new());
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"table" { in_table = true; cur_row = 0; }
                else if in_table && n.as_ref() == b"table-row" {
                    cur_col = 0; r_rep = 1;
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"number-rows-repeated" { r_rep = String::from_utf8_lossy(&a.value).parse().unwrap_or(1).min(SHEET_PREVIEW_ROWS); }
                    }
                } else if in_table && n.as_ref() == b"table-cell" {
                    in_cell = true; cell_txt.clear(); c_rep = 1;
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"number-columns-repeated" { c_rep = String::from_utf8_lossy(&a.value).parse().unwrap_or(1).min(SHEET_PREVIEW_COLS + 1); }
                    }
                } else if in_cell && n.as_ref() == b"p" { in_p = true; }
            }
            Ok(quick_xml::events::Event::Empty(e)) if in_table && e.local_name().as_ref() == b"table-cell" => {
                let mut rep = 1usize;
                for a in e.attributes().flatten() {
                    if a.key.local_name().as_ref() == b"number-columns-repeated" { rep = String::from_utf8_lossy(&a.value).parse().unwrap_or(1).min(SHEET_PREVIEW_COLS + 1); }
                }
                cur_col = cur_col.saturating_add(rep);
            }
            Ok(quick_xml::events::Event::Text(t)) if in_p => { if let Ok(u) = t.unescape() { cell_txt.push_str(&u); } }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"p" { in_p = false; }
                else if n.as_ref() == b"table-cell" && in_cell {
                    in_cell = false;
                    let tr = cell_txt.trim();
                    let is_num = looks_numeric(tr);
                    for dr in 0..r_rep {
                        let rr = cur_row + dr;
                        if rr >= SHEET_PREVIEW_ROWS { break; }
                        for dc in 0..c_rep {
                            let cc = cur_col + dc;
                            if cc >= SHEET_PREVIEW_COLS { break; }
                            if !tr.is_empty() { grid[rr][cc] = ThumbCell { text: tr.to_string(), bg: None, is_num }; }
                        }
                    }
                    cur_col = cur_col.saturating_add(c_rep);
                } else if n.as_ref() == b"table-row" && in_table {
                    cur_row = cur_row.saturating_add(r_rep);
                    if cur_row >= SHEET_PREVIEW_ROWS { break; }
                } else if n.as_ref() == b"table" && in_table { break; }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Some(grid)
}

fn extract_delimited_top_left(bytes: &[u8], ext: &str) -> Option<Vec<Vec<ThumbCell>>> {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(16_384)]);
    let first = text.lines().find(|l| !l.trim().is_empty())?;
    let delim = if ext == "tsv" { '\t' } else if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
    let mut grid = vec![vec![ThumbCell::default(); SHEET_PREVIEW_COLS]; SHEET_PREVIEW_ROWS];
    for (ri, line) in text.lines().filter(|l| !l.trim().is_empty()).take(SHEET_PREVIEW_ROWS).enumerate() {
        let (mut cols, mut cur, mut in_q) = (Vec::new(), String::new(), false);
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '"' {
                if in_q && chars.peek() == Some(&'"') { cur.push('"'); chars.next(); } else { in_q = !in_q; }
            } else if c == delim && !in_q {
                cols.push(std::mem::take(&mut cur));
                if cols.len() >= SHEET_PREVIEW_COLS { break; }
            } else { cur.push(c); }
        }
        if cols.len() < SHEET_PREVIEW_COLS { cols.push(cur); }
        for (ci, raw) in cols.into_iter().take(SHEET_PREVIEW_COLS).enumerate() {
            let tr = raw.trim().to_string();
            let is_num = ri > 0 && looks_numeric(&tr);
            grid[ri][ci] = ThumbCell { text: tr, bg: None, is_num };
        }
    }
    Some(grid)
}

#[allow(clippy::too_many_arguments)]
fn draw_page_or_slide_preview(fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize, is_doc: bool, bg: [u8; 3], accent: [u8; 3], blocks: &[(bool, String)], img: Option<(usize, usize, &[u8])>) {
    let pad = (vw / 42).max(2);
    let max_w = vw.saturating_sub(pad * 2).max(24);
    let max_h = vh.saturating_sub(pad).max(24);
    let (px, py, pw, ph) = if is_doc {
        let sw = ((max_w as f32 * 0.92) as usize).max(24);
        (vx + (vw - sw) / 2, vy + pad / 2, sw, max_h)
    } else {
        let mut sw = max_w;
        let mut sh = ((sw as f32) / (16.0 / 9.0)).round() as usize;
        if sh > max_h { sh = max_h; sw = ((sh as f32) * (16.0 / 9.0)).round() as usize; }
        (vx + (vw - sw) / 2, vy + (vh - sh) / 2, sw.max(24), sh.max(24))
    };
    fill_rect_masked(fb, mask, w, h, px, py, pw, ph, [bg[0], bg[1], bg[2], 255]);
    if is_doc {
        fill_rect_masked(fb, mask, w, h, px, py, pw, (ph / 28).max(3), [accent[0], accent[1], accent[2], 255]);
    } else {
        fill_rect_masked(fb, mask, w, h, px, py, (pw / 40).max(4), ph, [accent[0], accent[1], accent[2], 255]);
    }
    draw_rect_border_masked(fb, mask, w, h, px, py, pw, ph, [0xC7, 0xD0, 0xDC, 255]);
    let dark = rgb_luma(bg) < 128.0;
    let title_col = if dark { [0xF8, 0xFA, 0xFC, 255] } else { [0x0F, 0x17, 0x2A, 255] };
    let body_col = if dark { [0xCB, 0xD5, 0xE1, 255] } else { [0x33, 0x41, 0x55, 255] };
    let m_x = (pw / 16).max(8);
    let mut tx = px + m_x + if is_doc { 0 } else { 2 };
    let mut ty = py + (ph / 10).max(10);
    let clip_y1 = py + ph.saturating_sub(4);
    let mut text_right = px + pw.saturating_sub(m_x);
    if let Some((iw, ih, src)) = img {
        if !is_doc {
            let bw = (pw * 38 / 100).max(24);
            let bh = ph.saturating_sub(m_x * 2).max(20);
            let bx = px + pw - m_x / 2 - bw;
            blit_masked(fb, mask, w, h, bx, py + (ph - bh) / 2, bw, bh, src, iw, ih, false);
            text_right = bx.saturating_sub(6);
        }
    }
    let avail_w = text_right.saturating_sub(tx).max(18);
    let body_chars = (avail_w / 6).max(4);
    let title_scale = if w >= 200 && pw >= 150 { 2 } else { 1 };
    let title_chars = (avail_w / (6 * title_scale)).max(4);
    let mut drew_doc_img = false;
    for (bi, (is_h, text)) in blocks.iter().enumerate() {
        if ty + 8 >= clip_y1 { break; }
        if *is_h && bi == 0 {
            for line in wrap_words(text, title_chars, 2) {
                if ty + 7 * title_scale > clip_y1 { break; }
                draw_text_5x7_clipped(fb, mask, w, h, tx, ty, text_right, clip_y1, &line, title_col, title_scale);
                ty += 7 * title_scale + 4;
            }
            if ty + 3 < clip_y1 {
                fill_rect_masked(fb, mask, w, h, tx, ty, if is_doc { avail_w } else { avail_w * 2 / 3 }, 2, [accent[0], accent[1], accent[2], 180]);
                ty += 6;
            }
            if is_doc && !drew_doc_img {
                if let Some((iw, ih, src)) = img {
                    let ih_box = (ph * 36 / 100).min(clip_y1.saturating_sub(ty));
                    if ih_box >= 20 {
                        blit_masked(fb, mask, w, h, tx, ty, avail_w, ih_box, src, iw, ih, false);
                        ty += ih_box + 6;
                        drew_doc_img = true;
                    }
                }
            }
        } else if *is_h {
            ty += 2;
            if let Some(line) = wrap_words(text, body_chars, 1).first() {
                draw_text_5x7_clipped(fb, mask, w, h, tx, ty, text_right, clip_y1, line, [accent[0], accent[1], accent[2], 255], 1);
                ty += 10;
            }
        } else {
            let wrap_w = if is_doc { body_chars } else { body_chars.saturating_sub(2).max(4) };
            for (li, line) in wrap_words(text, wrap_w, if is_doc { 3 } else { 2 }).into_iter().enumerate() {
                if ty + 8 > clip_y1 { break; }
                let full = if is_doc { line } else if li == 0 { format!("- {}", line) } else { format!("  {}", line) };
                draw_text_5x7_clipped(fb, mask, w, h, tx, ty, text_right, clip_y1, &full, body_col, 1);
                ty += 10;
            }
            ty += 2;
        }
    }
    if is_doc && !drew_doc_img {
        if let Some((iw, ih, src)) = img {
            let ih_box = clip_y1.saturating_sub(ty);
            if ih_box >= 16 { blit_masked(fb, mask, w, h, tx, ty, avail_w, ih_box, src, iw, ih, false); }
        }
    }
    let _ = &mut tx;
}

#[allow(clippy::too_many_arguments)]
fn draw_spreadsheet_corner_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize, grid: &[Vec<ThumbCell>]) {
    let top_pad = (vh / 14).max(8);
    let side_pad = (vw / 24).max(6);
    let grid_h = ((vh.saturating_sub(top_pad) as f32) * 0.90).round() as usize;
    let gy = vy + top_pad;
    let gw = vw.saturating_sub(side_pad * 2).max(24);
    let gh = grid_h.max(24);
    let gutter_w = (gw / 9).clamp(13, 22);
    let hdr_h = (gh / 8).clamp(12, 18);
    let cell_w = (gw.saturating_sub(gutter_w)) / SHEET_PREVIEW_COLS;
    let cell_h = (gh.saturating_sub(hdr_h)) / SHEET_PREVIEW_ROWS;
    if cell_w < 8 || cell_h < 8 { return; }
    let total_w = gutter_w + cell_w * SHEET_PREVIEW_COLS;
    let total_h = hdr_h + cell_h * SHEET_PREVIEW_ROWS;
    let gx = vx + (vw.saturating_sub(total_w)) / 2;

    fill_rect_masked(fb, mask, w, h, gx, gy, total_w, total_h, [0xFF, 0xFF, 0xFF, 255]);
    fill_rect_masked(fb, mask, w, h, gx, gy, total_w, hdr_h, [0xED, 0xF1, 0xF5, 255]);
    fill_rect_masked(fb, mask, w, h, gx, gy, gutter_w, total_h, [0xED, 0xF1, 0xF5, 255]);
    let excel_green = [0x21, 0x73, 0x46, 255];
    fill_rect_masked(fb, mask, w, h, gx, gy, total_w, 3, excel_green);
    let row1_hdr = grid.first().map(|r| r.iter().any(|c| !c.text.is_empty() && !c.is_num)).unwrap_or(false);
    for ri in 0..SHEET_PREVIEW_ROWS {
        let cy0 = gy + hdr_h + ri * cell_h;
        for ci in 0..SHEET_PREVIEW_COLS {
            let cx0 = gx + gutter_w + ci * cell_w;
            let cell = grid.get(ri).and_then(|r| r.get(ci));
            let bg_rgb = cell.and_then(|c| c.bg).or_else(|| {
                if ri == 0 && row1_hdr { Some([0xE6, 0xF4, 0xEA]) } else if ri % 2 == 1 { Some([0xF8, 0xFA, 0xFC]) } else { None }
            });
            if let Some(bg) = bg_rgb {
                fill_rect_masked(fb, mask, w, h, cx0 + 1, cy0 + 1, cell_w.saturating_sub(1), cell_h.saturating_sub(1), [bg[0], bg[1], bg[2], 255]);
            }
            if let Some(cell) = cell {
                if !cell.text.is_empty() {
                    let dark_bg = bg_rgb.map(rgb_luma).unwrap_or(255.0) < 128.0;
                    let text_col = if dark_bg { [0xF8, 0xFA, 0xFC, 255] } else if ri == 0 && row1_hdr { [0x0F, 0x17, 0x2A, 255] } else { [0x1E, 0x29, 0x3B, 255] };
                    let max_chars = (cell_w.saturating_sub(7) / 6).max(1);
                    let snippet: String = cell.text.chars().take(max_chars).collect();
                    let text_px_w = snippet.chars().count() * 6;
                    let tx = if cell.is_num && text_px_w + 5 < cell_w { cx0 + cell_w - 4 - text_px_w } else { cx0 + 4 };
                    draw_text_5x7_clipped(fb, mask, w, h, tx, cy0 + cell_h.saturating_sub(7) / 2, cx0 + cell_w.saturating_sub(2), cy0 + cell_h.saturating_sub(1), &snippet, text_col, 1);
                }
            }
        }
    }
    let gl = [0xCB, 0xD5, 0xE1, 255];
    for ri in 0..=SHEET_PREVIEW_ROWS { draw_hline_masked(fb, mask, w, h, gx, gx + total_w, gy + hdr_h + ri * cell_h, gl); }
    for ci in 0..=SHEET_PREVIEW_COLS { draw_vline_masked(fb, mask, w, h, gx + gutter_w + ci * cell_w, gy, gy + total_h, gl); }
    draw_rect_border_masked(fb, mask, w, h, gx, gy, total_w, total_h, [0x94, 0xA3, 0xB8, 255]);
    draw_rect_border_masked(fb, mask, w, h, gx + gutter_w, gy + hdr_h, cell_w + 1, cell_h + 1, excel_green);
    draw_rect_border_masked(fb, mask, w, h, gx + gutter_w + 1, gy + hdr_h + 1, cell_w.saturating_sub(1), cell_h.saturating_sub(1), excel_green);
    let hc = [0x33, 0x41, 0x55, 255];
    for ci in 0..SHEET_PREVIEW_COLS {
        let lbl = char::from(b'A' + ci as u8).to_string();
        draw_text_5x7_clipped(fb, mask, w, h, gx + gutter_w + ci * cell_w + cell_w.saturating_sub(5) / 2, gy + hdr_h.saturating_sub(7) / 2 + 1, gx + gutter_w + (ci + 1) * cell_w, gy + hdr_h, &lbl, hc, 1);
    }
    for ri in 0..SHEET_PREVIEW_ROWS {
        let lbl = (ri + 1).to_string();
        draw_text_5x7_clipped(fb, mask, w, h, gx + gutter_w.saturating_sub(5) / 2, gy + hdr_h + ri * cell_h + cell_h.saturating_sub(7) / 2, gx + gutter_w, gy + hdr_h + (ri + 1) * cell_h, &lbl, hc, 1);
    }
}

// =========================================================================
// SILHOUETTES, INTERIOR MOTIFS, BADGE & PIXEL PRIMITIVES
// =========================================================================

#[inline]
fn clamp01(v: f32) -> f32 { v.clamp(0.0, 1.0) }
#[inline]
fn rgb_luma(c: [u8; 3]) -> f32 { 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32 }
fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        Some([u8::from_str_radix(&s[0..2], 16).ok()?, u8::from_str_radix(&s[2..4], 16).ok()?, u8::from_str_radix(&s[4..6], 16).ok()?])
    } else if s.len() == 8 {
        Some([u8::from_str_radix(&s[2..4], 16).ok()?, u8::from_str_radix(&s[4..6], 16).ok()?, u8::from_str_radix(&s[6..8], 16).ok()?])
    } else { None }
}
fn looks_numeric(s: &str) -> bool {
    let t = s.trim().trim_start_matches('$').trim_start_matches('+').trim_start_matches('-').trim_end_matches('%').replace(',', "");
    !t.is_empty() && t.parse::<f64>().is_ok()
}
fn parse_cell_ref(r: &str) -> Option<(usize, usize)> {
    let (mut col, mut saw, mut row_s) = (0usize, false, String::new());
    for b in r.bytes() {
        if b.is_ascii_alphabetic() { saw = true; col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1); }
        else if b.is_ascii_digit() { row_s.push(b as char); }
    }
    if !saw { return None; }
    Some((row_s.parse::<usize>().ok()?.saturating_sub(1), col.saturating_sub(1)))
}
fn wrap_words(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    if max_chars == 0 || max_lines == 0 { return Vec::new(); }
    let (mut lines, mut cur) = (Vec::new(), String::new());
    for word in text.split_whitespace() {
        let (wl, cl) = (word.chars().count(), cur.chars().count());
        if cl == 0 {
            if wl <= max_chars { cur.push_str(word); }
            else {
                lines.push(word.chars().take(max_chars).collect());
                if lines.len() >= max_lines { return lines; }
            }
        } else if cl + 1 + wl <= max_chars {
            cur.push(' '); cur.push_str(word);
        } else {
            lines.push(std::mem::take(&mut cur));
            if lines.len() >= max_lines { return lines; }
            if wl <= max_chars { cur.push_str(word); } else { cur = word.chars().take(max_chars).collect(); }
        }
    }
    if !cur.is_empty() && lines.len() < max_lines { lines.push(cur); }
    lines
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
}
#[inline]
fn sd_chamfered_box(px: f32, py: f32, bx: f32, by: f32, cut: f32) -> f32 {
    let (ax, ay) = (px.abs(), py.abs());
    (ax - bx).max(ay - by).max(((ax - (bx - cut)) + (ay - (by - cut)) - cut) * 0.70710678)
}
#[inline]
fn sd_hexagon_pointy(px: f32, py: f32, r: f32) -> f32 {
    let (ax, ay) = (px.abs(), py.abs());
    (ax - r * 0.8660254).max((ax * 0.8660254 + ay * 0.5) - r * 0.8660254)
}

fn eval_shape_sdf(style: ThumbStyle, nx: f32, ny: f32) -> f32 {
    let (cx, cy) = (nx - 0.5, ny - 0.49);
    match style {
        ThumbStyle::DocPortrait => sd_rounded_box(cx, cy, 0.34, 0.43, 0.06),
        ThumbStyle::PhotoLandscape | ThumbStyle::VideoLandscape | ThumbStyle::OfficeLandscape => sd_rounded_box(cx, cy, 0.44, 0.34, 0.06),
        ThumbStyle::VectorSquare | ThumbStyle::CodeSquare | ThumbStyle::FontSquare => sd_rounded_box(cx, cy, 0.40, 0.40, 0.07),
        ThumbStyle::MeshHexagon | ThumbStyle::BinaryHexagon => sd_hexagon_pointy(cx, cy, 0.45),
        ThumbStyle::CadOctagon | ThumbStyle::DataOctagon => sd_chamfered_box(cx, cy, 0.44, 0.35, 0.10),
        ThumbStyle::PrintDiamond => sd_rounded_box((cx + cy) * 0.70710678, (cy - cx) * 0.70710678, 0.31, 0.31, 0.055),
        ThumbStyle::AudioVinyl => (cx * cx + cy * cy).sqrt() - 0.42,
        ThumbStyle::WebBrowser => sd_rounded_box(cx, cy, 0.43, 0.36, 0.06),
        ThumbStyle::ArchiveFolder => sd_rounded_box(cx, cy - 0.04, 0.43, 0.33, 0.055).min(sd_rounded_box(cx + 0.18, cy + 0.30, 0.18, 0.09, 0.04)),
        ThumbStyle::GenericDogEar => sd_rounded_box(cx, cy, 0.34, 0.41, 0.045).max(((nx - 0.68) + (0.26 - ny)) * 0.70710678),
    }
}

fn content_bounds(style: ThumbStyle, w: usize, h: usize) -> (usize, usize, usize, usize) {
    let (wf, hf) = (w as f32, h as f32);
    let (x0, y0, x1, y1) = match style {
        ThumbStyle::DocPortrait => (0.18, 0.09, 0.82, 0.89),
        ThumbStyle::PhotoLandscape | ThumbStyle::VideoLandscape => (0.07, 0.16, 0.93, 0.81),
        ThumbStyle::OfficeLandscape => (0.08, 0.285, 0.92, 0.81),
        ThumbStyle::VectorSquare | ThumbStyle::CodeSquare | ThumbStyle::FontSquare => (0.12, 0.11, 0.88, 0.86),
        ThumbStyle::MeshHexagon | ThumbStyle::BinaryHexagon => (0.14, 0.11, 0.86, 0.86),
        ThumbStyle::CadOctagon | ThumbStyle::DataOctagon => (0.09, 0.16, 0.91, 0.81),
        ThumbStyle::PrintDiamond => (0.17, 0.17, 0.83, 0.81),
        ThumbStyle::AudioVinyl => (0.12, 0.11, 0.88, 0.87),
        ThumbStyle::WebBrowser => (0.09, 0.24, 0.91, 0.82),
        ThumbStyle::ArchiveFolder => (0.10, 0.22, 0.90, 0.82),
        ThumbStyle::GenericDogEar => (0.19, 0.12, 0.81, 0.85),
    };
    ((x0 * wf) as usize, (y0 * hf) as usize, (x1 * wf) as usize, (y1 * hf) as usize)
}

#[allow(clippy::too_many_arguments)]
fn draw_category_interior(fb: &mut [u8], mask: &[u8], w: usize, h: usize, style: ThumbStyle, rendered_live: bool, bytes: &[u8], vx: usize, vy: usize, vw: usize, vh: usize) {
    let (cx, cy, df) = (w as f32 * 0.5, h as f32 * 0.49, w as f32);
    match style {
        ThumbStyle::AudioVinyl => {
            let max_r = df * 0.38;
            for frac in [0.92f32, 0.80, 0.68, 0.56, 0.44] { draw_circle_ring_masked(fb, mask, w, h, cx, cy, max_r * frac, 1.1, LINE_DIM); }
            draw_circle_masked(fb, mask, w, h, cx, cy, max_r * 0.30, [0x1D, 0x20, 0x28, 255]);
            draw_circle_ring_masked(fb, mask, w, h, cx, cy, max_r * 0.30, 2.0, ACCENT_LIME);
            draw_circle_masked(fb, mask, w, h, cx, cy, max_r * 0.09, BG_DEEP);
        }
        ThumbStyle::VideoLandscape => {
            let r = df * 0.12;
            draw_circle_masked(fb, mask, w, h, cx, cy, r, [0x09, 0x0A, 0x0D, 165]);
            draw_circle_ring_masked(fb, mask, w, h, cx, cy, r, 2.0, [0xFF, 0xFF, 0xFF, 210]);
            let tr = r * 0.46;
            draw_play_triangle_masked(fb, mask, w, h, cx + tr * 0.16, cy, tr, [0xFF, 0xFF, 0xFF, 235]);
        }
        ThumbStyle::BinaryHexagon => {
            let mut y = vy + 10;
            let step = (vh / 9).max(10);
            for row in 0..8 {
                if y + 8 >= vy + vh { break; }
                let mut line = format!("{:04X}:", row * 4);
                for bi in 0..4 {
                    if let Some(&b) = bytes.get(row * 4 + bi) { line.push_str(&format!(" {:02X}", b)); } else { line.push_str(" --"); }
                }
                draw_text_5x7_masked(fb, mask, w, h, vx + 8, y, &line, if row == 0 { ACCENT_LIME } else { TEXT_MUTED }, 1);
                y += step;
            }
        }
        ThumbStyle::FontSquare => {
            let bs = (w / 44).clamp(3, 7);
            let ty = (df * 0.24) as usize;
            draw_text_5x7_masked(fb, mask, w, h, w.saturating_sub(12 * bs) / 2, ty, "AA", TEXT_LIGHT, bs);
            let ss = if w >= 200 { 2 } else { 1 };
            let sub = "ABCDEF 0123";
            draw_text_5x7_masked(fb, mask, w, h, w.saturating_sub(sub.len() * 6 * ss) / 2, ty + 7 * bs + 12, sub, TEXT_MUTED, ss);
        }
        ThumbStyle::DataOctagon if !rendered_live => {
            let (cols, rows, cw) = (3usize, 5usize, vw / 3);
            let rh = (vh * 3 / 4) / rows;
            let ty0 = vy + 6;
            fill_rect_masked(fb, mask, w, h, vx + 4, ty0, vw.saturating_sub(8), rh, [0x1C, 0x20, 0x2A, 255]);
            for r in 0..=rows { draw_hline_masked(fb, mask, w, h, vx + 4, vx + vw - 4, ty0 + r * rh, LINE_DIM); }
            for c in 1..cols { draw_vline_masked(fb, mask, w, h, vx + c * cw, ty0, ty0 + rows * rh, LINE_DIM); }
            draw_text_5x7_masked(fb, mask, w, h, vx + 10, ty0 + 4, "ID", ACCENT_LIME, 1);
            draw_text_5x7_masked(fb, mask, w, h, vx + cw + 8, ty0 + 4, "NAME", TEXT_LIGHT, 1);
            draw_text_5x7_masked(fb, mask, w, h, vx + cw * 2 + 8, ty0 + 4, "VAL", TEXT_LIGHT, 1);
        }
        ThumbStyle::OfficeLandscape if !rendered_live => {
            draw_placeholder_lines(fb, mask, w, h, vx + 10, (df * 0.34) as usize, vw.saturating_sub(20), 4);
        }
        ThumbStyle::DocPortrait | ThumbStyle::ArchiveFolder | ThumbStyle::GenericDogEar if !rendered_live => {
            draw_placeholder_lines(fb, mask, w, h, vx + 10, vy + 12, vw.saturating_sub(20), 5);
        }
        _ => {}
    }
}

fn draw_placeholder_lines(fb: &mut [u8], mask: &[u8], w: usize, h: usize, x0: usize, y0: usize, max_w: usize, count: usize) {
    let step = (h / 18).max(8);
    let bh = (h / 64).max(2);
    for i in 0..count {
        let y = y0 + i * step;
        if y + bh >= h { break; }
        let frac = match i % 4 { 0 => 0.85, 1 => 0.68, 2 => 0.92, _ => 0.54 };
        fill_rect_masked(fb, mask, w, h, x0, y, (max_w as f32 * frac) as usize, bh, if i == 0 { TEXT_MUTED } else { LINE_DIM });
    }
}

fn draw_extension_badge(fb: &mut [u8], w: usize, h: usize, style: ThumbStyle, ext: &str, adaptive: Option<AdaptiveCardRect>) {
    let df = w as f32;
    let fs = if w >= 220 { if ext.len() <= 4 { 3 } else { 2 } } else if w >= 120 { 2 } else { 1 };
    let tw = ext.len() * 6 * fs - fs;
    let th = 7 * fs;
    let (bx, by, bw, bh, rad) = if let Some(card) = adaptive {
        let bw = (tw as f32 + df * 0.17).clamp(df * 0.34, df * 0.74);
        let bh = (th as f32 + df * 0.075).clamp(df * 0.15, df * 0.22);
        let bh_n = bh / df;
        let bot = card.cy + card.by;
        let cy_n = if card.by < 0.26 { bot + bh_n * (0.12 + 0.44 * ((0.26 - card.by) / 0.15).clamp(0.0, 1.0)) } else { bot };
        (df * 0.5, df * cy_n.min(1.0 - bh_n * 0.5 - 0.015), bw, bh, bh * 0.5)
    } else {
        match style {
            ThumbStyle::DocPortrait => {
                let bh = (th as f32 + df * 0.08).clamp(df * 0.15, df * 0.22);
                (df * 0.5, df * 0.48, df * 0.78, bh, bh * 0.26)
            }
            ThumbStyle::OfficeLandscape => {
                let bh = (th as f32 + df * 0.04).clamp(df * 0.115, df * 0.155);
                (df * 0.5, df * 0.205, df * 0.84, bh, bh * 0.45)
            }
            _ => {
                let bw = (tw as f32 + df * 0.17).clamp(df * 0.34, df * 0.74);
                let bh = (th as f32 + df * 0.075).clamp(df * 0.15, df * 0.22);
                let cy = match style {
                    ThumbStyle::PhotoLandscape | ThumbStyle::VideoLandscape | ThumbStyle::CadOctagon | ThumbStyle::DataOctagon | ThumbStyle::WebBrowser => df * 0.83,
                    _ => df * 0.86,
                };
                (df * 0.5, cy, bw, bh, bh * 0.5)
            }
        }
    };
    let (x0, x1) = (((bx - bw * 0.5 - 2.0).max(0.0)) as usize, ((bx + bw * 0.5 + 2.0).min(df)) as usize);
    let (y0, y1) = (((by - bh * 0.5 - 2.0).max(0.0)) as usize, ((by + bh * 0.5 + 2.0).min(h as f32)) as usize);
    for y in y0..y1 {
        let py = y as f32 + 0.5 - by;
        for x in x0..x1 {
            let a = clamp01(0.5 - sd_rounded_box(x as f32 + 0.5 - bx, py, bw * 0.5, bh * 0.5, rad));
            if a > 0.0 { blend_px(fb, w, x, y, [ACCENT_LIME[0], ACCENT_LIME[1], ACCENT_LIME[2], (a * 255.0) as u8]); }
        }
    }
    let tx = (bx - tw as f32 * 0.5).round().max(0.0) as usize;
    let ty = (by - th as f32 * 0.5).round().max(0.0) as usize;
    draw_text_5x7_unclipped(fb, w, h, tx, ty, ext, INK_BLACK, fs);
    if fs >= 2 { draw_text_5x7_unclipped(fb, w, h, tx + 1, ty, ext, INK_BLACK, fs); }
}

#[inline]
fn blend_px(fb: &mut [u8], w: usize, x: usize, y: usize, col: [u8; 4]) {
    let a = col[3] as u32;
    if a == 0 { return; }
    let idx = (y * w + x) * 4;
    if a == 255 { fb[idx..idx + 4].copy_from_slice(&col); return; }
    let dst_a = fb[idx + 3] as u32;
    let out_a = a + (dst_a * (255 - a) + 127) / 255;
    if out_a == 0 { return; }
    for c in 0..3 {
        fb[idx + c] = ((col[c] as u32 * a + ((fb[idx + c] as u32 * dst_a * (255 - a)) / 255)) / out_a).min(255) as u8;
    }
    fb[idx + 3] = out_a.min(255) as u8;
}

fn fill_rect_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, rx: usize, ry: usize, rw: usize, rh: usize, col: [u8; 4]) {
    for y in ry..(ry + rh).min(h) {
        for x in rx..(rx + rw).min(w) {
            let ma = mask[y * w + x] as u32;
            if ma > 0 { blend_px(fb, w, x, y, [col[0], col[1], col[2], ((col[3] as u32 * ma) / 255) as u8]); }
        }
    }
}
fn draw_hline_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, x0: usize, x1: usize, y: usize, col: [u8; 4]) {
    if y >= h { return; }
    for x in x0..x1.min(w) {
        let ma = mask[y * w + x] as u32;
        if ma > 0 { blend_px(fb, w, x, y, [col[0], col[1], col[2], ((col[3] as u32 * ma) / 255) as u8]); }
    }
}
fn draw_vline_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, x: usize, y0: usize, y1: usize, col: [u8; 4]) {
    if x >= w { return; }
    for y in y0..y1.min(h) {
        let ma = mask[y * w + x] as u32;
        if ma > 0 { blend_px(fb, w, x, y, [col[0], col[1], col[2], ((col[3] as u32 * ma) / 255) as u8]); }
    }
}
fn draw_rect_border_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, x: usize, y: usize, rw: usize, rh: usize, col: [u8; 4]) {
    if rw == 0 || rh == 0 { return; }
    draw_hline_masked(fb, mask, w, h, x, x + rw, y, col);
    draw_hline_masked(fb, mask, w, h, x, x + rw, y + rh - 1, col);
    draw_vline_masked(fb, mask, w, h, x, y, y + rh, col);
    draw_vline_masked(fb, mask, w, h, x + rw - 1, y, y + rh, col);
}
fn draw_circle_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, col: [u8; 4]) {
    for y in ((cy - r - 1.0).max(0.0) as usize)..((cy + r + 2.0).min(h as f32) as usize) {
        let dy = y as f32 + 0.5 - cy;
        for x in ((cx - r - 1.0).max(0.0) as usize)..((cx + r + 2.0).min(w as f32) as usize) {
            let ma = mask[y * w + x] as f32 / 255.0;
            if ma <= 0.0 { continue; }
            let dx = x as f32 + 0.5 - cx;
            let a = clamp01(0.5 - ((dx * dx + dy * dy).sqrt() - r)) * ma * (col[3] as f32 / 255.0);
            if a > 0.0 { blend_px(fb, w, x, y, [col[0], col[1], col[2], (a * 255.0) as u8]); }
        }
    }
}
fn draw_circle_ring_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, thick: f32, col: [u8; 4]) {
    let o = r + thick + 1.0;
    for y in ((cy - o).max(0.0) as usize)..((cy + o + 1.0).min(h as f32) as usize) {
        let dy = y as f32 + 0.5 - cy;
        for x in ((cx - o).max(0.0) as usize)..((cx + o + 1.0).min(w as f32) as usize) {
            let ma = mask[y * w + x] as f32 / 255.0;
            if ma <= 0.0 { continue; }
            let dx = x as f32 + 0.5 - cx;
            let a = clamp01(thick * 0.5 + 0.5 - ((dx * dx + dy * dy).sqrt() - r).abs()) * ma * (col[3] as f32 / 255.0);
            if a > 0.0 { blend_px(fb, w, x, y, [col[0], col[1], col[2], (a * 255.0) as u8]); }
        }
    }
}
fn draw_play_triangle_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, col: [u8; 4]) {
    let (p0, p1, p2) = ((cx - r * 0.65, cy - r * 0.85), (cx - r * 0.65, cy + r * 0.85), (cx + r * 0.95, cy));
    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
    if area.abs() < 1e-4 { return; }
    for y in (p0.1.floor().max(0.0) as usize)..(p1.1.ceil().min(h as f32) as usize) {
        let fy = y as f32 + 0.5;
        for x in (p0.0.floor().max(0.0) as usize)..(p2.0.ceil().min(w as f32) as usize) {
            if mask[y * w + x] == 0 { continue; }
            let fx = x as f32 + 0.5;
            let w0 = ((p1.0 - fx) * (p2.1 - fy) - (p1.1 - fy) * (p2.0 - fx)) / area;
            let w1 = ((p2.0 - fx) * (p0.1 - fy) - (p2.1 - fy) * (p0.0 - fx)) / area;
            if w0 >= 0.0 && w1 >= 0.0 && (1.0 - w0 - w1) >= 0.0 { blend_px(fb, w, x, y, col); }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize, src: &[u8], sw: usize, sh: usize, cover: bool) {
    if sw == 0 || sh == 0 || src.len() < sw * sh * 4 { return; }
    let scale = if cover { (vw as f32 / sw as f32).max(vh as f32 / sh as f32) } else { (vw as f32 / sw as f32).min(vh as f32 / sh as f32) };
    let dw = ((sw as f32 * scale).round() as usize).max(1);
    let dh = ((sh as f32 * scale).round() as usize).max(1);
    let ox = vx as isize + (vw as isize - dw as isize) / 2;
    let oy = vy as isize + (vh as isize - dh as isize) / 2;
    blit_scaled(fb, mask, w, h, vx, vy, vw, vh, ox, oy, dw, dh, src, sw, sh);
}
#[allow(clippy::too_many_arguments)]
fn blit_top_width_fit_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize, src: &[u8], sw: usize, sh: usize) {
    if sw == 0 || sh == 0 || src.len() < sw * sh * 4 { return; }
    let dw = vw.max(1);
    let dh = ((sh as f32 * (vw as f32 / sw as f32)).round() as usize).max(1);
    blit_scaled(fb, mask, w, h, vx, vy, vw, vh, vx as isize, vy as isize, dw, dh, src, sw, sh);
}
#[allow(clippy::too_many_arguments)]
fn blit_scaled(fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize, ox: isize, oy: isize, dw: usize, dh: usize, src: &[u8], sw: usize, sh: usize) {
    for py in vy..(vy + vh).min(h) {
        let ly = py as isize - oy;
        if ly < 0 || ly >= dh as isize { continue; }
        let fy = (ly as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5;
        let y0 = (fy.floor().max(0.0) as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for px in vx..(vx + vw).min(w) {
            let ma = mask[py * w + px] as u32;
            if ma == 0 { continue; }
            let lx = px as isize - ox;
            if lx < 0 || lx >= dw as isize { continue; }
            let fx = (lx as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5;
            let x0 = (fx.floor().max(0.0) as usize).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let (i00, i10, i01, i11) = ((y0 * sw + x0) * 4, (y0 * sw + x1) * 4, (y1 * sw + x0) * 4, (y1 * sw + x1) * 4);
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

fn draw_code_lines_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, vx: usize, vy: usize, vw: usize, vh: usize, text: &str) {
    let mut y = vy + 10;
    let max_c = (vw.saturating_sub(16) / 6).max(8);
    for (li, line) in text.lines().take(20).enumerate() {
        if y + 9 >= vy + vh { break; }
        let col = if line.trim_start().starts_with("//") || line.trim_start().starts_with('#') { TEXT_MUTED } else if li % 4 == 0 { ACCENT_LIME } else { TEXT_LIGHT };
        let snip: String = line.chars().take(max_c).collect();
        draw_text_5x7_masked(fb, mask, w, h, vx + 8, y, &snip, col, 1);
        y += 10;
    }
}

fn draw_text_5x7_masked(fb: &mut [u8], mask: &[u8], w: usize, h: usize, x0: usize, y0: usize, text: &str, col: [u8; 4], scale: usize) {
    draw_text_5x7_clipped(fb, mask, w, h, x0, y0, w, h, text, col, scale);
}

#[allow(clippy::too_many_arguments)]
fn draw_text_5x7_clipped(fb: &mut [u8], mask: &[u8], w: usize, h: usize, x0: usize, y0: usize, cx1: usize, cy1: usize, text: &str, col: [u8; 4], scale: usize) {
    let (mx, my, mut cx) = (cx1.min(w), cy1.min(h), x0);
    for ch in text.chars() {
        if cx + 5 * scale > mx { break; }
        let g = glyph_5x7(ch.to_ascii_uppercase());
        for (row, &bits) in g.iter().enumerate() {
            if y0 + row * scale >= my { break; }
            for ci in 0..5 {
                if (bits & (1 << (4 - ci))) != 0 {
                    for sy in 0..scale {
                        let ty = y0 + row * scale + sy;
                        if ty >= my { break; }
                        for sx in 0..scale {
                            let tx = cx + ci * scale + sx;
                            if tx < mx && mask[ty * w + tx] > 128 { blend_px(fb, w, tx, ty, col); }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

fn draw_text_5x7_unclipped(fb: &mut [u8], w: usize, h: usize, x0: usize, y0: usize, text: &str, col: [u8; 4], scale: usize) {
    let mut cx = x0;
    for ch in text.chars() {
        let g = glyph_5x7(ch.to_ascii_uppercase());
        for (row, &bits) in g.iter().enumerate() {
            for ci in 0..5 {
                if (bits & (1 << (4 - ci))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let (tx, ty) = (cx + ci * scale + sx, y0 + row * scale + sy);
                            if tx < w && ty < h { blend_px(fb, w, tx, ty, col); }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
        if cx >= w { break; }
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

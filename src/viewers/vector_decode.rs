use crate::detector::ImageKind;
use crate::viewers::image_decode::{ImageFrame, ImageLayer, LoadedImage};
use resvg::{tiny_skia, usvg};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

/// Decode any Section 3 Vector Graphics, Drawing & Design format into a displayable `LoadedImage`.
/// (PDF-compatible `.ai` files are routed directly to `LoadedPdf` via `hayro` in `app.rs`.)
pub fn decode_vector_file(
    path: &Path,
    bytes: &[u8],
    kind: ImageKind,
) -> Result<LoadedImage, String> {
    match kind {
        ImageKind::Svg => decode_svg(path, bytes),
        ImageKind::EpsPs | ImageKind::Illustrator => decode_eps_or_ps(path, bytes, kind),
        ImageKind::Icns => decode_icns(bytes),
        ImageKind::Cur => decode_cur(bytes),
        ImageKind::Ani => decode_ani(bytes),
        ImageKind::Xpm => decode_xpm(bytes),
        ImageKind::Sketch => decode_sketch(bytes),
        ImageKind::Fig => decode_fig(bytes),
        ImageKind::CorelDraw => decode_corel(bytes),
        ImageKind::Affinity => decode_affinity(bytes, path),
        ImageKind::Metafile => decode_metafile(path, bytes),
        _ => Err(format!(
            "Unsupported vector/design format: {}",
            kind.display_name()
        )),
    }
}

fn cached_system_fontdb() -> std::sync::Arc<usvg::fontdb::Database> {
    static FONT_DB: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> =
        std::sync::OnceLock::new();
    std::sync::Arc::clone(FONT_DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        std::sync::Arc::new(db)
    }))
}

fn svg_may_use_fonts(bytes: &[u8]) -> bool {
    let lower = bytes.to_ascii_lowercase();
    lower.windows(5).any(|w| w == b"<text")
        || lower.windows(6).any(|w| w == b"<tspan")
        || lower.windows(11).any(|w| w == b"font-family")
}

fn empty_fontdb() -> std::sync::Arc<usvg::fontdb::Database> {
    static EMPTY_DB: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> =
        std::sync::OnceLock::new();
    std::sync::Arc::clone(EMPTY_DB.get_or_init(|| std::sync::Arc::new(usvg::fontdb::Database::new())))
}

fn decompress_svg_bytes_raw(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if bytes.len() >= 2 && bytes[0] == 0x1F && bytes[1] == 0x8B {
        let mut dec = flate2::read::GzDecoder::new(Cursor::new(bytes));
        let mut out = Vec::new();
        if dec.read_to_end(&mut out).is_ok() {
            return std::borrow::Cow::Owned(out);
        }
    }
    std::borrow::Cow::Borrowed(bytes)
}

fn tree_has_svg_filters(group: &usvg::Group) -> bool {
    if !group.filters().is_empty() {
        return true;
    }
    for child in group.children() {
        if let usvg::Node::Group(g) = child {
            if tree_has_svg_filters(g) {
                return true;
            }
        }
    }
    false
}

fn render_svg_tree_fast(tree: &usvg::Tree, w: u32, h: u32, base_w: f32, base_h: f32) -> Option<Vec<u8>> {
    let stride = (w as usize).saturating_mul(4);
    let total = stride.saturating_mul(h as usize);
    if total == 0 || w == 0 || h == 0 {
        return None;
    }
    let tf = tiny_skia::Transform::from_scale(w as f32 / base_w, h as f32 / base_h);
    let mut premul = vec![0u8; total];
    let max_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 6);
    if max_threads >= 2 && h >= 256 && !tree_has_svg_filters(tree.root()) {
        let n_bands = max_threads.min((h as usize) / 64).max(1);
        let band_h = ((h as usize) + n_bands - 1) / n_bands;
        std::thread::scope(|s| {
            for (bi, slice) in premul.chunks_mut(stride * band_h).enumerate() {
                let y0 = (bi * band_h) as f32;
                let this_h = (slice.len() / stride) as u32;
                if this_h == 0 {
                    continue;
                }
                let band_tf = tf.post_translate(0.0, -y0);
                s.spawn(move || {
                    if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(slice, w, this_h) {
                        resvg::render(tree, band_tf, &mut pm);
                    }
                });
            }
        });
    } else if let Some(mut pm) = tiny_skia::PixmapMut::from_bytes(&mut premul, w, h) {
        resvg::render(tree, tf, &mut pm);
    } else {
        return None;
    }
    Some(premul)
}

fn unpremultiply_rgba_with_alpha(premul: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(premul.len());
    let mut has_alpha = false;
    for px in premul.chunks_exact(4) {
        let a = px[3];
        if a < 255 {
            has_alpha = true;
        }
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            out.extend_from_slice(px);
        } else {
            let af = 255.0 / a as f32;
            out.push((px[0] as f32 * af).min(255.0) as u8);
            out.push((px[1] as f32 * af).min(255.0) as u8);
            out.push((px[2] as f32 * af).min(255.0) as u8);
            out.push(a);
        }
    }
    (out, has_alpha)
}

// =========================================================================
// 1. SVG / SVGZ (via resvg 0.47 + usvg + tiny-skia)
// =========================================================================
fn decode_svg(path: &Path, bytes: &[u8]) -> Result<LoadedImage, String> {
    let is_svgz = bytes.len() >= 2 && bytes[0] == 0x1F && bytes[1] == 0x8B;
    // Decompress SVGZ once and reuse across font scan, usvg parse, and layer extraction.
    let xml_bytes = decompress_svg_bytes_raw(bytes);
    let mut opt = usvg::Options::default();
    if let Some(parent) = path.parent() {
        opt.resources_dir = Some(parent.to_path_buf());
    }
    opt.font_family = "Sans Serif".to_string();
    // Skip expensive system font scan on SVGs without text elements (FigCraft-style fast open).
    opt.fontdb = if svg_may_use_fonts(&xml_bytes) {
        cached_system_fontdb()
    } else {
        empty_fontdb()
    };

    let tree = usvg::Tree::from_data(&xml_bytes, &opt)
        .map_err(|e| format!("SVG/SVGZ parse error: {}", e))?;
    let sz = tree.size();
    let base_w = sz.width().max(1.0);
    let base_h = sz.height().max(1.0);

    // Fast parallel base fallback (<= 768px); multi-threaded 256x256 tile cache supplies Hi-DPI sharpness.
    let scale = (768.0 / base_w.max(base_h)).clamp(1.0, 4.0);
    let w = ((base_w * scale).ceil() as u32).clamp(1, 1536);
    let h = ((base_h * scale).ceil() as u32).clamp(1, 1536);

    let premul = render_svg_tree_fast(&tree, w, h, base_w, base_h)
        .ok_or_else(|| "Failed to allocate SVG pixmap".to_string())?;
    let (rgba, has_alpha) = unpremultiply_rgba_with_alpha(&premul);

    // Extract toggleable top-level SVG `<g id="...">` layers only when `<g` is present.
    let raw_svg_xml = String::from_utf8_lossy(&xml_bytes).into_owned();
    let svg_layers = if xml_bytes.windows(2).any(|w| w == b"<g") {
        extract_svg_layers(&raw_svg_xml, w, h)
    } else {
        Vec::new()
    };

    Ok(LoadedImage {
        kind: ImageKind::Svg,
        width: w,
        height: h,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: svg_layers,
        raw_psd_bytes: if raw_svg_xml.is_empty() { None } else { Some(raw_svg_xml.into_bytes()) },
        hdr_preview_rgb: None,
        svg_tree: Some(std::sync::Arc::new(tree)),
        svg_viewbox: Some((base_w, base_h)),
        figma_doc: None,
        hdr_rgb: None,
        color_info: if is_svgz {
            "VECTOR SVGZ (GZIP)".to_string()
        } else {
            "VECTOR SVG".to_string()
        },
        bit_depth: "SCALABLE".to_string(),
        has_alpha,
        decode_notice: None,
        extra_notes: vec![
            (
                "VIEWBOX".into(),
                format!("{:.1} × {:.1} PX", base_w, base_h),
            ),
            ("ENGINE".into(), "TILED RESVG + CULLING".into()),
        ],
    })
}

fn extract_svg_layers(xml: &str, w: u32, h: u32) -> Vec<ImageLayer> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut layers = Vec::new();
    let mut g_depth: usize = 0;
    let mut in_defs = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let ln = e.local_name();
                if ln.as_ref() == b"defs" || ln.as_ref() == b"clipPath" || ln.as_ref() == b"mask" {
                    in_defs = true;
                } else if !in_defs && ln.as_ref() == b"g" {
                    if g_depth == 0 {
                        let mut id_val = None;
                        let mut label_val = None;
                        let mut hidden = false;
                        for attr in e.attributes().flatten() {
                            let k = String::from_utf8_lossy(attr.key.as_ref());
                            let v = String::from_utf8_lossy(&attr.value);
                            if k == "id" && !v.trim().is_empty() {
                                id_val = Some(v.trim().to_string());
                            } else if k.ends_with("label") && !v.trim().is_empty() {
                                label_val = Some(v.trim().to_string());
                            } else if k == "display" && v.trim().eq_ignore_ascii_case("none") {
                                hidden = true;
                            } else if k == "style" && v.to_ascii_lowercase().contains("display:none") {
                                hidden = true;
                            }
                        }
                        if let Some(id) = id_val {
                            let display_name = match label_val {
                                Some(lbl) if lbl != id => format!("{} (#{})", lbl, id),
                                _ => id,
                            };
                            layers.push(ImageLayer {
                                name: display_name,
                                visible: !hidden,
                                opacity: 1.0,
                                offset_x: 0,
                                offset_y: 0,
                                width: w,
                                height: h,
                                rgba: None,
                                psd_index: None,
                                toggleable: true,
                            });
                        }
                    }
                    g_depth += 1;
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let ln = e.local_name();
                if ln.as_ref() == b"defs" || ln.as_ref() == b"clipPath" || ln.as_ref() == b"mask" {
                    in_defs = false;
                } else if !in_defs && ln.as_ref() == b"g" {
                    g_depth = g_depth.saturating_sub(1);
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
        if layers.len() >= 64 {
            break;
        }
    }
    layers
}

/// Re-parse and re-rasterize an SVG with hidden layers masked via injected CSS `display:none!important`.
pub fn recomposite_svg_with_layers(
    raw_svg_bytes: &[u8],
    layers: &[ImageLayer],
    w: u32,
    h: u32,
) -> Option<(std::sync::Arc<usvg::Tree>, Vec<u8>)> {
    let xml = String::from_utf8_lossy(raw_svg_bytes);
    let mut css = String::new();
    for layer in layers {
        if !layer.visible {
            let id = if let Some(idx) = layer.name.rfind("(#") {
                layer.name[idx + 2..].trim_end_matches(')')
            } else {
                layer.name.as_str()
            };
            if !id.is_empty() {
                let escaped = id.replace('\\', "\\\\").replace('"', "\\\"");
                css.push_str(&format!("[id=\"{}\"] {{ display: none !important; visibility: hidden !important; }} ", escaped));
            }
        }
    }
    let modified = if css.is_empty() {
        xml.into_owned()
    } else if let Some(svg_start) = xml.find("<svg") {
        if let Some(gt_rel) = xml[svg_start..].find('>') {
            let insert_at = svg_start + gt_rel + 1;
            format!("{}<style>{}</style>{}", &xml[..insert_at], css, &xml[insert_at..])
        } else {
            xml.into_owned()
        }
    } else {
        xml.into_owned()
    };

    let mut opt = usvg::Options::default();
    opt.font_family = "Sans Serif".to_string();
    opt.fontdb = if svg_may_use_fonts(modified.as_bytes()) {
        cached_system_fontdb()
    } else {
        empty_fontdb()
    };
    let tree = usvg::Tree::from_data(modified.as_bytes(), &opt).ok()?;
    let sz = tree.size();
    let base_w = sz.width().max(1.0);
    let base_h = sz.height().max(1.0);
    let premul = render_svg_tree_fast(&tree, w.max(1), h.max(1), base_w, base_h)?;
    let (rgba, _) = unpremultiply_rgba_with_alpha(&premul);
    Some((std::sync::Arc::new(tree), rgba))
}

// =========================================================================
// 2. EPS / PS / Legacy PostScript AI
// =========================================================================
fn silent_vec_cmd(prog: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(prog);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn try_external_eps_render(path: &Path) -> Option<(u32, u32, Vec<u8>, String)> {
    let tmp_png = std::env::temp_dir().join(format!(
        "ufo_eps_{}_{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));

    // 1. Ghostscript (industry-standard PostScript/EPS renderer, crisp 240 DPI RGBA)
    let gs_bins: &[&str] = if cfg!(target_os = "windows") {
        &["gswin64c", "gswin32c", "gs"]
    } else {
        &["gs"]
    };
    for bin in gs_bins {
        if let Ok(st) = silent_vec_cmd(bin)
            .args([
                "-dSAFER",
                "-dBATCH",
                "-dNOPAUSE",
                "-dEPSCrop",
                "-sDEVICE=pngalpha",
                "-r240",
                "-dTextAlphaBits=4",
                "-dGraphicsAlphaBits=4",
            ])
            .arg(format!("-sOutputFile={}", tmp_png.display()))
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            if st.success() && tmp_png.exists() {
                if let Ok(img) = image::open(&tmp_png) {
                    let _ = std::fs::remove_file(&tmp_png);
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    return Some((w, h, rgba.into_raw(), "GHOSTSCRIPT".to_string()));
                }
            }
        }
    }

    // 2. Inkscape CLI fallback
    if let Ok(st) = silent_vec_cmd("inkscape")
        .arg(path)
        .args(["--export-type=png", "--export-dpi=240"])
        .arg(format!("--export-filename={}", tmp_png.display()))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
    {
        if st.success() && tmp_png.exists() {
            if let Ok(img) = image::open(&tmp_png) {
                let _ = std::fs::remove_file(&tmp_png);
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                return Some((w, h, rgba.into_raw(), "INKSCAPE".to_string()));
            }
        }
    }

    // 3. ImageMagick fallback
    for bin in ["magick", "convert"] {
        if let Ok(st) = silent_vec_cmd(bin)
            .args(["-density", "240"])
            .arg(path)
            .arg(&tmp_png)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            if st.success() && tmp_png.exists() {
                if let Ok(img) = image::open(&tmp_png) {
                    let _ = std::fs::remove_file(&tmp_png);
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    return Some((w, h, rgba.into_raw(), "IMAGEMAGICK".to_string()));
                }
            }
        }
    }

    let _ = std::fs::remove_file(&tmp_png);
    None
}

/// Extract the PostScript payload from a DOS Binary EPS (`C5 D0 D3 C6`) container if present.
fn extract_eps_postscript_stream(bytes: &[u8]) -> &[u8] {
    if bytes.len() >= 30 && bytes[0..4] == [0xC5, 0xD0, 0xD3, 0xC6] {
        let ps_off = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let ps_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        if ps_len > 8 && ps_off + ps_len <= bytes.len() {
            return &bytes[ps_off..ps_off + ps_len];
        }
    }
    bytes
}

/// Choose a crisp, memory-safe DPI for EPS/PS based on its `%%BoundingBox` / `%%HiResBoundingBox`.
fn pick_eps_dpi(ps_bytes: &[u8]) -> f64 {
    let head = String::from_utf8_lossy(&ps_bytes[..ps_bytes.len().min(8192)]);
    for line in head.lines().take(120) {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("%%HiResBoundingBox:")
            .or_else(|| trimmed.strip_prefix("%%BoundingBox:"))
        {
            let nums: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .collect();
            if nums.len() >= 4 && nums[2] > nums[0] && nums[3] > nums[1] {
                let max_pt = (nums[2] - nums[0]).max(nums[3] - nums[1]).max(1.0);
                // Aim for ~1800px on the longest edge, clamped to [72, 300] DPI
                return (1800.0 * 72.0 / max_pt).clamp(72.0, 300.0);
            }
        }
    }
    180.0
}

/// Pure-Rust PostScript Level 3 / EPS renderer powered by `stet` (35 embedded fonts, zero C deps).
fn try_stet_eps_render(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let ps_stream = extract_eps_postscript_stream(bytes);
    if ps_stream.is_empty() {
        return None;
    }
    let dpi = pick_eps_dpi(ps_stream);
    let ps_owned = ps_stream.to_vec();

    std::panic::catch_unwind(move || {
        let mut interp = stet::Interpreter::builder()
            .safer()
            .suppress_output()
            .page_background(stet::PageBackground::Transparent)
            .build();

        let mut pages = match interp.render(&ps_owned, dpi) {
            Ok(p) => p,
            Err(_) => Vec::new(),
        };

        // Standard EPS files omit `showpage`; append one and re-render if no page was emitted.
        if pages.is_empty() {
            let mut with_showpage = Vec::with_capacity(ps_owned.len() + 12);
            with_showpage.extend_from_slice(&ps_owned);
            with_showpage.extend_from_slice(b"\nshowpage\n");
            let mut interp2 = stet::Interpreter::builder()
                .safer()
                .suppress_output()
                .page_background(stet::PageBackground::Transparent)
                .build();
            if let Ok(p) = interp2.render(&with_showpage, dpi) {
                pages = p;
            }
        }

        let page = pages.into_iter().next()?;
        if page.width == 0
            || page.height == 0
            || page.rgba.len() < (page.width as usize) * (page.height as usize) * 4
        {
            return None;
        }
        Some((page.width, page.height, page.rgba))
    })
    .ok()
    .flatten()
}

fn decode_eps_or_ps(path: &Path, bytes: &[u8], kind: ImageKind) -> Result<LoadedImage, String> {
    // 0. If the EPS/AI file is actually PDF-compatible (%PDF- header), render cleanly with hayro!
    if bytes.starts_with(b"%PDF-") || bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        if let Ok(mut doc) = crate::viewers::pdf_viewer::LoadedPdf::from_bytes(bytes.to_vec()) {
            doc.rasterize_page(0, 2.5);
            if doc.cached_width > 0 && doc.cached_height > 0 && !doc.raw_page_rgba.is_empty() {
                return Ok(LoadedImage {
                    kind,
                    width: doc.cached_width,
                    height: doc.cached_height,
                    frames: vec![ImageFrame { rgba: doc.raw_page_rgba, delay_ms: 0 }],
                    layers: Vec::new(),
                    raw_psd_bytes: None,
                    hdr_preview_rgb: None,
                    svg_tree: None,
                    svg_viewbox: None,
                    figma_doc: None,
                    hdr_rgb: None,
                    color_info: format!("{} PDF-VECTOR", kind.short_badge()),
                    bit_depth: "SCALABLE".to_string(),
                    has_alpha: false,
                    decode_notice: None,
                    extra_notes: vec![("ENGINE".into(), "HAYRO PDF VECTOR".into())],
                });
            }
        }
    }

    // 0a. Primary pure-Rust PostScript Level 3 / EPS engine (`stet`) — works out-of-the-box with zero external tools!
    if let Some((w, h, rgba)) = try_stet_eps_render(bytes) {
        let has_alpha = rgba.chunks_exact(4).any(|p| p[3] < 255);
        return Ok(LoadedImage {
            kind,
            width: w,
            height: h,
            frames: vec![ImageFrame { rgba, delay_ms: 0 }],
            layers: Vec::new(),
            raw_psd_bytes: None,
            hdr_preview_rgb: None,
            svg_tree: None,
            svg_viewbox: None,
            figma_doc: None,
            hdr_rgb: None,
            color_info: format!("{} VECTOR (STET PS3)", kind.short_badge()),
            bit_depth: "SCALABLE".to_string(),
            has_alpha,
            decode_notice: None,
            extra_notes: vec![("ENGINE".into(), "STET PURE-RUST PS3".into())],
        });
    }

    // 0b. Fallback: system Ghostscript / Inkscape / ImageMagick CLI if installed
    if path.exists() {
        if let Some((w, h, rgba, engine)) = try_external_eps_render(path) {
            let has_alpha = rgba.chunks_exact(4).any(|p| p[3] < 255);
            return Ok(LoadedImage {
                kind,
                width: w,
                height: h,
                frames: vec![ImageFrame { rgba, delay_ms: 0 }],
                layers: Vec::new(),
                raw_psd_bytes: None,
                hdr_preview_rgb: None,
                svg_tree: None,
                svg_viewbox: None,
                figma_doc: None,
                hdr_rgb: None,
                color_info: format!("{} VECTOR ({})", kind.short_badge(), engine),
                bit_depth: "SCALABLE".to_string(),
                has_alpha,
                decode_notice: None,
                extra_notes: vec![("ENGINE".into(), engine)],
            });
        }
    }
    // A. DOS Binary EPS header (C5 D0 D3 C6) — often carries a crisp embedded TIFF preview
    if bytes.len() >= 30 && bytes[0..4] == [0xC5, 0xD0, 0xD3, 0xC6] {
        let tiff_off = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as usize;
        let tiff_len = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]) as usize;
        if tiff_len > 16 && tiff_off + tiff_len <= bytes.len() {
            if let Ok(dyn_img) = image::load_from_memory(&bytes[tiff_off..tiff_off + tiff_len]) {
                let rgba_img = dyn_img.to_rgba8();
                let (w, h) = rgba_img.dimensions();
                return Ok(LoadedImage {
                    kind,
                    width: w,
                    height: h,
                    frames: vec![ImageFrame {
                        rgba: rgba_img.into_raw(),
                        delay_ms: 0,
                    }],
                    layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                    hdr_rgb: None,
                    color_info: "EPS EMBEDDED TIFF".to_string(),
                    bit_depth: "8-BIT/CH".to_string(),
                    has_alpha: true,
                    decode_notice: Some(
                        "Rendered embedded TIFF preview from DOS Binary EPS container.".into(),
                    ),
                    extra_notes: vec![("CONTAINER".into(), "DOS BINARY EPS".into())],
                });
            }
        }
    }

    // B. Check for embedded PNG/JPEG preview anywhere inside the file
    if let Some((w, h, rgba, tag)) = scan_largest_embedded_raster(bytes) {
        return Ok(LoadedImage {
            kind,
            width: w,
            height: h,
            frames: vec![ImageFrame { rgba, delay_ms: 0 }],
            layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
            hdr_rgb: None,
            color_info: format!("{} PREVIEW ({})", kind.short_badge(), tag),
            bit_depth: "8-BIT/CH".to_string(),
            has_alpha: true,
            decode_notice: Some(format!(
                "Displayed embedded {} preview from {} file.",
                tag,
                kind.display_name()
            )),
            extra_notes: Vec::new(),
        });
    }

    // C. Native PostScript / EPS vector path interpreter (moveto/lineto/curveto/fill/stroke)
    let text = String::from_utf8_lossy(bytes);
    render_postscript_paths(&text, kind)
}

fn render_postscript_paths(text: &str, kind: ImageKind) -> Result<LoadedImage, String> {
    let mut bbox = (0.0f32, 0.0f32, 612.0f32, 792.0f32);
    for line in text.lines().take(200) {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("%%BoundingBox:")
            .or_else(|| trimmed.strip_prefix("%%HiResBoundingBox:"))
        {
            let nums: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|t| t.parse::<f32>().ok())
                .collect();
            if nums.len() >= 4 && nums[2] > nums[0] && nums[3] > nums[1] {
                bbox = (nums[0], nums[1], nums[2], nums[3]);
                break;
            }
        }
    }

    let bw = (bbox.2 - bbox.0).max(1.0);
    let bh = (bbox.3 - bbox.1).max(1.0);
    let scale = (1200.0 / bw.max(bh)).clamp(0.5, 6.0);
    let w = ((bw * scale).ceil() as u32).clamp(64, 2400);
    let h = ((bh * scale).ceil() as u32).clamp(64, 2400);

    let mut pixmap = tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| "Failed to allocate PostScript pixmap".to_string())?;
    pixmap.fill(tiny_skia::Color::WHITE);

    #[derive(Clone, Copy)]
    struct PsState {
        ctm: [f32; 6],
        rgba: [f32; 4],
        line_width: f32,
    }
    fn mul_ctm(m1: [f32; 6], m2: [f32; 6]) -> [f32; 6] {
        [
            m1[0] * m2[0] + m1[2] * m2[1],
            m1[1] * m2[0] + m1[3] * m2[1],
            m1[0] * m2[2] + m1[2] * m2[3],
            m1[1] * m2[2] + m1[3] * m2[3],
            m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
            m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
        ]
    }
    let mut gs = PsState {
        ctm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        rgba: [0.0, 0.0, 0.0, 1.0],
        line_width: 1.5,
    };
    let mut gs_stack: Vec<PsState> = Vec::new();
    let mut stack: Vec<f32> = Vec::new();
    let mut pb = tiny_skia::PathBuilder::new();
    let mut cur = (0.0f32, 0.0f32);
    let mut ops_drawn = 0usize;
    let mut in_binary_data = false;

    let to_px = |x: f32, y: f32, ctm: [f32; 6]| -> (f32, f32) {
        let wx = ctm[0] * x + ctm[2] * y + ctm[4];
        let wy = ctm[1] * x + ctm[3] * y + ctm[5];
        ((wx - bbox.0) * scale, (bbox.3 - wy) * scale)
    };

    // Clean PostScript tokenizer that skips (...) literal strings, <...> hex data, and comments
    let mut tokens: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("%%BeginBinary") || trimmed.starts_with("%%BeginData") {
            in_binary_data = true;
            continue;
        }
        if trimmed.starts_with("%%EndBinary") || trimmed.starts_with("%%EndData") {
            in_binary_data = false;
            continue;
        }
        if in_binary_data || trimmed.starts_with('%') {
            continue;
        }
        let bytes_l = trimmed.as_bytes();
        let mut i = 0usize;
        let mut paren_depth = 0usize;
        let mut in_hex = false;
        let mut cur_tok = String::new();
        while i < bytes_l.len() {
            let b = bytes_l[i];
            if paren_depth > 0 {
                if b == b'\\' && i + 1 < bytes_l.len() {
                    i += 2;
                    continue;
                }
                if b == b'(' {
                    paren_depth += 1;
                } else if b == b')' {
                    paren_depth -= 1;
                }
                i += 1;
                continue;
            }
            if in_hex {
                if b == b'>' {
                    in_hex = false;
                }
                i += 1;
                continue;
            }
            match b {
                b'%' => break,
                b'(' => {
                    if !cur_tok.is_empty() {
                        tokens.push(std::mem::take(&mut cur_tok));
                    }
                    paren_depth = 1;
                }
                b'<' => {
                    if !cur_tok.is_empty() {
                        tokens.push(std::mem::take(&mut cur_tok));
                    }
                    in_hex = true;
                }
                b' ' | b'\t' | b'\r' | b'\n' | b'[' | b']' | b'{' | b'}' => {
                    if !cur_tok.is_empty() {
                        tokens.push(std::mem::take(&mut cur_tok));
                    }
                }
                _ => cur_tok.push(b as char),
            }
            i += 1;
        }
        if !cur_tok.is_empty() {
            tokens.push(cur_tok);
        }
    }

    for tok_str in &tokens {
        let tok = tok_str.as_str();
        if let Ok(v) = tok.parse::<f32>() {
            if v.is_finite() {
                stack.push(v);
                if stack.len() > 256 {
                    stack.drain(0..128);
                }
            }
            continue;
        }
        match tok {
            "gsave" | "q" => {
                if gs_stack.len() < 64 {
                    gs_stack.push(gs);
                }
            }
            "grestore" | "Q" => {
                if let Some(prev) = gs_stack.pop() {
                    gs = prev;
                }
            }
            "translate" if stack.len() >= 2 => {
                let ty = stack.pop().unwrap();
                let tx = stack.pop().unwrap();
                gs.ctm = mul_ctm(gs.ctm, [1.0, 0.0, 0.0, 1.0, tx, ty]);
            }
            "scale" if stack.len() >= 2 => {
                let sy = stack.pop().unwrap();
                let sx = stack.pop().unwrap();
                gs.ctm = mul_ctm(gs.ctm, [sx, 0.0, 0.0, sy, 0.0, 0.0]);
            }
            "rotate" if !stack.is_empty() => {
                let deg = stack.pop().unwrap().to_radians();
                let (s, c) = deg.sin_cos();
                gs.ctm = mul_ctm(gs.ctm, [c, s, -s, c, 0.0, 0.0]);
            }
            "concat" | "cm" if stack.len() >= 6 => {
                let f = stack.pop().unwrap();
                let e = stack.pop().unwrap();
                let d = stack.pop().unwrap();
                let c = stack.pop().unwrap();
                let b = stack.pop().unwrap();
                let a = stack.pop().unwrap();
                gs.ctm = mul_ctm(gs.ctm, [a, b, c, d, e, f]);
            }
            "newpath" | "n" => {
                pb = tiny_skia::PathBuilder::new();
            }
            "moveto" | "m" if stack.len() >= 2 => {
                let y = stack.pop().unwrap();
                let x = stack.pop().unwrap();
                cur = (x, y);
                let (px, py) = to_px(x, y, gs.ctm);
                pb.move_to(px, py);
            }
            "rmoveto" if stack.len() >= 2 => {
                let dy = stack.pop().unwrap();
                let dx = stack.pop().unwrap();
                cur = (cur.0 + dx, cur.1 + dy);
                let (px, py) = to_px(cur.0, cur.1, gs.ctm);
                pb.move_to(px, py);
            }
            "lineto" | "l" | "L" if stack.len() >= 2 => {
                let y = stack.pop().unwrap();
                let x = stack.pop().unwrap();
                cur = (x, y);
                let (px, py) = to_px(x, y, gs.ctm);
                pb.line_to(px, py);
            }
            "rlineto" if stack.len() >= 2 => {
                let dy = stack.pop().unwrap();
                let dx = stack.pop().unwrap();
                cur = (cur.0 + dx, cur.1 + dy);
                let (px, py) = to_px(cur.0, cur.1, gs.ctm);
                pb.line_to(px, py);
            }
            "curveto" | "c" | "C" if stack.len() >= 6 => {
                let y3 = stack.pop().unwrap();
                let x3 = stack.pop().unwrap();
                let y2 = stack.pop().unwrap();
                let x2 = stack.pop().unwrap();
                let y1 = stack.pop().unwrap();
                let x1 = stack.pop().unwrap();
                cur = (x3, y3);
                let (p1x, p1y) = to_px(x1, y1, gs.ctm);
                let (p2x, p2y) = to_px(x2, y2, gs.ctm);
                let (p3x, p3y) = to_px(x3, y3, gs.ctm);
                pb.cubic_to(p1x, p1y, p2x, p2y, p3x, p3y);
            }
            "rcurveto" if stack.len() >= 6 => {
                let dy3 = stack.pop().unwrap();
                let dx3 = stack.pop().unwrap();
                let dy2 = stack.pop().unwrap();
                let dx2 = stack.pop().unwrap();
                let dy1 = stack.pop().unwrap();
                let dx1 = stack.pop().unwrap();
                let (x0, y0) = cur;
                cur = (x0 + dx3, y0 + dy3);
                let (p1x, p1y) = to_px(x0 + dx1, y0 + dy1, gs.ctm);
                let (p2x, p2y) = to_px(x0 + dx2, y0 + dy2, gs.ctm);
                let (p3x, p3y) = to_px(cur.0, cur.1, gs.ctm);
                pb.cubic_to(p1x, p1y, p2x, p2y, p3x, p3y);
            }
            "arc" | "arcn" if stack.len() >= 5 => {
                let a2 = stack.pop().unwrap();
                let a1 = stack.pop().unwrap();
                let r = stack.pop().unwrap().abs();
                let cy = stack.pop().unwrap();
                let cx = stack.pop().unwrap();
                let mut end_deg = a2;
                if tok == "arc" {
                    while end_deg < a1 {
                        end_deg += 360.0;
                    }
                } else {
                    while end_deg > a1 {
                        end_deg -= 360.0;
                    }
                }
                let steps = ((end_deg - a1).abs() / 10.0).ceil().clamp(4.0, 72.0) as usize;
                for s_idx in 0..=steps {
                    let t = s_idx as f32 / steps as f32;
                    let ang = (a1 + (end_deg - a1) * t).to_radians();
                    let ax = cx + r * ang.cos();
                    let ay = cy + r * ang.sin();
                    cur = (ax, ay);
                    let (px, py) = to_px(ax, ay, gs.ctm);
                    if s_idx == 0 {
                        pb.move_to(px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                }
            }
            "rectfill" | "rectstroke" if stack.len() >= 4 => {
                let rh = stack.pop().unwrap();
                let rw = stack.pop().unwrap();
                let ry = stack.pop().unwrap();
                let rx = stack.pop().unwrap();
                let mut rpb = tiny_skia::PathBuilder::new();
                let (p0x, p0y) = to_px(rx, ry, gs.ctm);
                let (p1x, p1y) = to_px(rx + rw, ry, gs.ctm);
                let (p2x, p2y) = to_px(rx + rw, ry + rh, gs.ctm);
                let (p3x, p3y) = to_px(rx, ry + rh, gs.ctm);
                rpb.move_to(p0x, p0y);
                rpb.line_to(p1x, p1y);
                rpb.line_to(p2x, p2y);
                rpb.line_to(p3x, p3y);
                rpb.close();
                if let Some(path) = rpb.finish() {
                    let mut paint = tiny_skia::Paint::default();
                    paint.anti_alias = true;
                    paint.set_color(tiny_skia::Color::from_rgba(gs.rgba[0], gs.rgba[1], gs.rgba[2], gs.rgba[3]).unwrap());
                    if tok == "rectfill" {
                        pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
                    } else {
                        let mut st = tiny_skia::Stroke::default();
                        st.width = (gs.line_width * scale).clamp(0.5, 64.0);
                        pixmap.stroke_path(&path, &paint, &st, tiny_skia::Transform::identity(), None);
                    }
                    ops_drawn += 1;
                }
            }
            "closepath" | "h" => {
                pb.close();
            }
            "setrgbcolor" | "rg" | "RG" if stack.len() >= 3 => {
                let b = stack.pop().unwrap().clamp(0.0, 1.0);
                let g = stack.pop().unwrap().clamp(0.0, 1.0);
                let r = stack.pop().unwrap().clamp(0.0, 1.0);
                gs.rgba = [r, g, b, 1.0];
            }
            "setcmykcolor" | "k" | "K" if stack.len() >= 4 => {
                let k = stack.pop().unwrap().clamp(0.0, 1.0);
                let y = stack.pop().unwrap().clamp(0.0, 1.0);
                let m = stack.pop().unwrap().clamp(0.0, 1.0);
                let c = stack.pop().unwrap().clamp(0.0, 1.0);
                gs.rgba = [(1.0 - c) * (1.0 - k), (1.0 - m) * (1.0 - k), (1.0 - y) * (1.0 - k), 1.0];
            }
            "setgray" | "g" | "G" if !stack.is_empty() => {
                let g = stack.pop().unwrap().clamp(0.0, 1.0);
                gs.rgba = [g, g, g, 1.0];
            }
            "setlinewidth" | "w" if !stack.is_empty() => {
                gs.line_width = stack.pop().unwrap().abs().clamp(0.1, 64.0);
            }
            "fill" | "f" | "F" | "eofill" | "f*" => {
                if let Some(path) = pb.finish() {
                    let rule = if tok == "eofill" || tok == "f*" {
                        tiny_skia::FillRule::EvenOdd
                    } else {
                        tiny_skia::FillRule::Winding
                    };
                    let mut paint = tiny_skia::Paint::default();
                    paint.anti_alias = true;
                    paint.set_color(tiny_skia::Color::from_rgba(gs.rgba[0], gs.rgba[1], gs.rgba[2], gs.rgba[3]).unwrap());
                    pixmap.fill_path(&path, &paint, rule, tiny_skia::Transform::identity(), None);
                    ops_drawn += 1;
                }
                pb = tiny_skia::PathBuilder::new();
            }
            "stroke" | "S" | "s" => {
                if tok == "s" {
                    pb.close();
                }
                if let Some(path) = pb.finish() {
                    let mut paint = tiny_skia::Paint::default();
                    paint.anti_alias = true;
                    paint.set_color(tiny_skia::Color::from_rgba(gs.rgba[0], gs.rgba[1], gs.rgba[2], gs.rgba[3]).unwrap());
                    let mut stroke = tiny_skia::Stroke::default();
                    let ctm_scale = (gs.ctm[0].hypot(gs.ctm[1]) + gs.ctm[2].hypot(gs.ctm[3])) * 0.5;
                    stroke.width = (gs.line_width * ctm_scale.max(0.2) * scale).clamp(0.5, 64.0);
                    pixmap.stroke_path(
                        &path,
                        &paint,
                        &stroke,
                        tiny_skia::Transform::identity(),
                        None,
                    );
                    ops_drawn += 1;
                }
                pb = tiny_skia::PathBuilder::new();
            }
            "B" | "b" | "B*" | "b*" => {
                if tok == "b" || tok == "b*" {
                    pb.close();
                }
                if let Some(path) = pb.finish() {
                    let mut paint = tiny_skia::Paint::default();
                    paint.anti_alias = true;
                    paint.set_color(tiny_skia::Color::from_rgba(gs.rgba[0], gs.rgba[1], gs.rgba[2], gs.rgba[3]).unwrap());
                    let rule = if tok.ends_with('*') { tiny_skia::FillRule::EvenOdd } else { tiny_skia::FillRule::Winding };
                    pixmap.fill_path(&path, &paint, rule, tiny_skia::Transform::identity(), None);
                    let mut stroke = tiny_skia::Stroke::default();
                    stroke.width = (gs.line_width * scale).clamp(0.5, 64.0);
                    pixmap.stroke_path(&path, &paint, &stroke, tiny_skia::Transform::identity(), None);
                    ops_drawn += 1;
                }
                pb = tiny_skia::PathBuilder::new();
            }
            _ => {}
        }
    }

    let rgba = unpremultiply_rgba(pixmap.data());
    Ok(LoadedImage {
        kind,
        width: w,
        height: h,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        hdr_rgb: None,
        color_info: "POSTSCRIPT VECTOR".to_string(),
        bit_depth: "SCALABLE".to_string(),
        has_alpha: false,
        decode_notice: if ops_drawn == 0 {
            Some("PostScript file contained complex macros/fonts; showing bounding canvas.".into())
        } else {
            None
        },
        extra_notes: vec![
            (
                "BOUNDING BOX".into(),
                format!("{:.0}×{:.0} PT", bw, bh),
            ),
            ("VECTOR OPS".into(), format!("{} PATHS", ops_drawn)),
        ],
    })
}

// =========================================================================
// 3. ICNS (Apple Icon Container — PNG, JPEG 2000, Legacy RLE)
// =========================================================================
fn decode_icns(bytes: &[u8]) -> Result<LoadedImage, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"icns" {
        return Err("Invalid ICNS header (missing 'icns' magic)".into());
    }
    let total_len = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let limit = total_len.min(bytes.len());

    let mut offset = 8usize;
    let mut best: Option<(u32, u32, Vec<u8>, String)> = None;
    let mut found_types: Vec<String> = Vec::new();

    while offset + 8 <= limit {
        let tag = String::from_utf8_lossy(&bytes[offset..offset + 4]).to_string();
        let chunk_len = u32::from_be_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        if chunk_len < 8 || offset + chunk_len > limit {
            break;
        }
        let payload = &bytes[offset + 8..offset + chunk_len];
        found_types.push(tag.clone());

        // PNG chunk inside ICNS (ic10, ic09, ic08, ic07, icp6, icp5, icp4, ic11..ic14)
        if payload.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            if let Ok(dyn_img) = image::load_from_memory(payload) {
                let rgba = dyn_img.to_rgba8();
                let (w, h) = rgba.dimensions();
                if best.as_ref().map_or(true, |b| w * h > b.0 * b.1) {
                    best = Some((w, h, rgba.into_raw(), format!("PNG ({})", tag)));
                }
            }
        } else if payload.len() >= 12
            && (payload[0..12]
                == [0x00, 0x00, 0x00, 0x0C, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A]
                || payload.starts_with(&[0xFF, 0x4F]))
        {
            // JPEG 2000 chunk inside ICNS
            if let Ok(jp2) = jpeg2k::Image::from_bytes(payload) {
                if let Ok(dyn_img) = image::DynamicImage::try_from(&jp2) {
                    let rgba = dyn_img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    if best.as_ref().map_or(true, |b| w * h > b.0 * b.1) {
                        best = Some((w, h, rgba.into_raw(), format!("JP2 ({})", tag)));
                    }
                }
            }
        }
        offset += chunk_len;
    }

    let (w, h, rgba, chosen) =
        best.ok_or_else(|| "ICNS contained no decodable PNG or JPEG 2000 icon chunks".to_string())?;
    let has_alpha = rgba.chunks_exact(4).any(|p| p[3] < 255);

    Ok(LoadedImage {
        kind: ImageKind::Icns,
        width: w,
        height: h,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        hdr_rgb: None,
        color_info: format!("APPLE ICNS · {}", chosen),
        bit_depth: "8-BIT/CH".to_string(),
        has_alpha,
        decode_notice: None,
        extra_notes: vec![("ICON CHUNKS".into(), found_types.join(", "))],
    })
}

// =========================================================================
// 4. CUR (Windows Cursor — ICO structure with type=2 + Hotspot X,Y)
// =========================================================================
fn decode_cur(bytes: &[u8]) -> Result<LoadedImage, String> {
    if bytes.len() < 22 || bytes[0] != 0 || bytes[1] != 0 {
        return Err("Invalid Windows CUR header".into());
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let hotspot_x = u16::from_le_bytes([bytes[10], bytes[11]]);
    let hotspot_y = u16::from_le_bytes([bytes[12], bytes[13]]);

    // Patch type byte 2 (CUR) -> 1 (ICO) so `image`'s ICO decoder handles BMP/PNG cursor entries cleanly
    let mut patched = bytes.to_vec();
    patched[2] = 1;
    patched[3] = 0;

    let dyn_img = image::load_from_memory_with_format(&patched, image::ImageFormat::Ico)
        .or_else(|_| image::load_from_memory(&patched))
        .map_err(|e| format!("CUR decode error: {}", e))?;
    let rgba_img = dyn_img.to_rgba8();
    let (w, h) = rgba_img.dimensions();
    let rgba = rgba_img.into_raw();
    let has_alpha = rgba.chunks_exact(4).any(|p| p[3] < 255);

    Ok(LoadedImage {
        kind: ImageKind::Cur,
        width: w,
        height: h,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        hdr_rgb: None,
        color_info: "WINDOWS CURSOR".to_string(),
        bit_depth: "8-BIT/CH".to_string(),
        has_alpha,
        decode_notice: None,
        extra_notes: vec![
            ("HOTSPOT".into(), format!("({}, {}) PX", hotspot_x, hotspot_y)),
            ("ENTRIES".into(), format!("{} IMAGES", count)),
        ],
    })
}

// =========================================================================
// 5. ANI (Animated Windows Cursor — RIFF ACON container)
// =========================================================================
fn decode_ani(bytes: &[u8]) -> Result<LoadedImage, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"ACON" {
        return Err("Invalid ANI header (expected RIFF/ACON)".into());
    }

    let mut default_jiffies = 6u32; // 6/60s = 100ms
    let mut rates: Vec<u32> = Vec::new();
    let mut raw_frames: Vec<(u32, u32, Vec<u8>)> = Vec::new();

    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let fourcc = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let data_start = pos + 8;
        let data_end = (data_start + size).min(bytes.len());
        let data = &bytes[data_start..data_end];

        if fourcc == b"anih" && data.len() >= 32 {
            let jif = u32::from_le_bytes([data[28], data[29], data[30], data[31]]);
            if jif > 0 {
                default_jiffies = jif;
            }
        } else if fourcc == b"rate" {
            for c in data.chunks_exact(4) {
                rates.push(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
        } else if fourcc == b"LIST" && data.len() >= 4 && &data[0..4] == b"fram" {
            let mut fpos = 4usize;
            while fpos + 8 <= data.len() {
                let fcc = &data[fpos..fpos + 4];
                let fsz = u32::from_le_bytes([
                    data[fpos + 4],
                    data[fpos + 5],
                    data[fpos + 6],
                    data[fpos + 7],
                ]) as usize;
                let fstart = fpos + 8;
                let fend = (fstart + fsz).min(data.len());
                if fcc == b"icon" && fend > fstart {
                    let mut icon_bytes = data[fstart..fend].to_vec();
                    if icon_bytes.len() >= 4 && icon_bytes[2] == 2 {
                        icon_bytes[2] = 1;
                    }
                    if let Ok(dyn_img) =
                        image::load_from_memory_with_format(&icon_bytes, image::ImageFormat::Ico)
                            .or_else(|_| image::load_from_memory(&icon_bytes))
                    {
                        let rgba = dyn_img.to_rgba8();
                        raw_frames.push((rgba.width(), rgba.height(), rgba.into_raw()));
                    }
                }
                fpos = fend + (fsz & 1);
            }
        }

        pos = data_end + (size & 1);
    }

    if raw_frames.is_empty() {
        return Err("ANI file contained no decodable cursor frames".into());
    }

    let (w, h) = (raw_frames[0].0, raw_frames[0].1);
    let mut frames = Vec::with_capacity(raw_frames.len());
    for (idx, (fw, fh, rgba)) in raw_frames.into_iter().enumerate() {
        let jif = rates.get(idx).copied().unwrap_or(default_jiffies).max(1);
        let delay_ms = ((jif as f32 / 60.0) * 1000.0).round() as u32;
        if fw == w && fh == h {
            frames.push(ImageFrame {
                rgba,
                delay_ms: delay_ms.max(20),
            });
        }
    }

    let n = frames.len();
    Ok(LoadedImage {
        kind: ImageKind::Ani,
        width: w,
        height: h,
        frames,
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        hdr_rgb: None,
        color_info: format!("ANIMATED CURSOR ({} FRAMES)", n),
        bit_depth: "8-BIT/CH".to_string(),
        has_alpha: true,
        decode_notice: None,
        extra_notes: vec![("FRAMES".into(), format!("{} CURSOR FRAMES", n))],
    })
}

// =========================================================================
// 6. XPM (X PixMap — XPM3 C-string format)
// =========================================================================
fn decode_xpm(bytes: &[u8]) -> Result<LoadedImage, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut strings: Vec<String> = Vec::new();
    let mut in_str = false;
    let mut esc = false;
    let mut cur = String::new();

    for ch in text.chars() {
        if in_str {
            if esc {
                cur.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
                strings.push(std::mem::take(&mut cur));
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_str = true;
        }
    }

    if strings.is_empty() {
        return Err("XPM file contains no quoted strings".into());
    }
    let header: Vec<usize> = strings[0]
        .split_whitespace()
        .filter_map(|t| t.parse::<usize>().ok())
        .collect();
    if header.len() < 4 {
        return Err("Invalid XPM header (expected: width height ncolors cpp)".into());
    }
    let (w, h, ncolors, cpp) = (header[0], header[1], header[2], header[3]);
    if w == 0 || h == 0 || cpp == 0 || strings.len() < 1 + ncolors + h {
        return Err("Truncated XPM image data".into());
    }

    let mut palette: HashMap<String, [u8; 4]> = HashMap::new();
    for entry in &strings[1..1 + ncolors] {
        if entry.len() < cpp {
            continue;
        }
        let key = entry[..cpp].to_string();
        let rest = entry[cpp..].trim();
        let col = parse_xpm_color_def(rest);
        palette.insert(key, col);
    }

    let mut rgba = vec![0u8; w * h * 4];
    let mut has_alpha = false;
    for (y, row) in strings[1 + ncolors..1 + ncolors + h].iter().enumerate() {
        let row_bytes = row.as_bytes();
        for x in 0..w {
            let start = x * cpp;
            let end = start + cpp;
            let px = if end <= row_bytes.len() {
                let key = std::str::from_utf8(&row_bytes[start..end]).unwrap_or("");
                palette.get(key).copied().unwrap_or([0, 0, 0, 255])
            } else {
                [0, 0, 0, 0]
            };
            if px[3] < 255 {
                has_alpha = true;
            }
            let di = (y * w + x) * 4;
            rgba[di..di + 4].copy_from_slice(&px);
        }
    }

    Ok(LoadedImage {
        kind: ImageKind::Xpm,
        width: w as u32,
        height: h as u32,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        hdr_rgb: None,
        color_info: format!("XPM3 ({} COLORS)", ncolors),
        bit_depth: "INDEXED".to_string(),
        has_alpha,
        decode_notice: None,
        extra_notes: vec![("CHARS/PIXEL".into(), format!("{} CPP", cpp))],
    })
}

fn parse_xpm_color_def(def: &str) -> [u8; 4] {
    let tokens: Vec<&str> = def.split_whitespace().collect();
    for i in 0..tokens.len() {
        if matches!(tokens[i], "c" | "g" | "m" | "s") && i + 1 < tokens.len() {
            let val = tokens[i + 1];
            if val.eq_ignore_ascii_case("none") {
                return [0, 0, 0, 0];
            }
            if let Some(hex) = val.strip_prefix('#') {
                if hex.len() == 6 {
                    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(0);
                    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(0);
                    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(0);
                    return [r, g, b, 255];
                } else if hex.len() == 12 {
                    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(0);
                    let g = u8::from_str_radix(&hex[4..6], 16).unwrap_or(0);
                    let b = u8::from_str_radix(&hex[8..10], 16).unwrap_or(0);
                    return [r, g, b, 255];
                } else if hex.len() == 3 {
                    let r = u8::from_str_radix(&hex[0..1], 16).unwrap_or(0) * 17;
                    let g = u8::from_str_radix(&hex[1..2], 16).unwrap_or(0) * 17;
                    let b = u8::from_str_radix(&hex[2..3], 16).unwrap_or(0) * 17;
                    return [r, g, b, 255];
                }
            }
            return match val.to_ascii_lowercase().as_str() {
                "black" => [0, 0, 0, 255],
                "white" => [255, 255, 255, 255],
                "red" => [230, 40, 40, 255],
                "green" => [40, 200, 70, 255],
                "blue" => [40, 100, 240, 255],
                "yellow" => [250, 220, 40, 255],
                "cyan" => [40, 220, 230, 255],
                "magenta" => [220, 50, 200, 255],
                "gray" | "grey" => [140, 140, 140, 255],
                "orange" => [255, 140, 30, 255],
                _ => [180, 180, 180, 255],
            };
        }
    }
    [0, 0, 0, 255]
}

// =========================================================================
// 7. SKETCH (.sketch — ZIP design container)
// =========================================================================
fn decode_sketch(bytes: &[u8]) -> Result<LoadedImage, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Sketch archive error: {}", e))?;

    let mut page_count = 0usize;
    let mut image_count = 0usize;
    let mut preview_name: Option<String> = None;

    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let n = f.name().to_string();
            if n.starts_with("pages/") && n.ends_with(".json") {
                page_count += 1;
            }
            if n.starts_with("images/") && !n.ends_with('/') {
                image_count += 1;
            }
            if n == "previews/preview.png" {
                preview_name = Some(n);
            } else if preview_name.is_none()
                && (n.ends_with(".png") || n.ends_with(".jpg") || n.ends_with(".jpeg"))
            {
                preview_name = Some(n);
            }
        }
    }

    let pname = preview_name
        .ok_or_else(|| "Sketch file contains no embedded preview image".to_string())?;
    let mut buf = Vec::new();
    archive
        .by_name(&pname)
        .map_err(|e| format!("Sketch preview read error: {}", e))?
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;

    let dyn_img = image::load_from_memory(&buf).map_err(|e| format!("Sketch PNG error: {}", e))?;
    let rgba_img = dyn_img.to_rgba8();
    let (w, h) = rgba_img.dimensions();

    Ok(LoadedImage {
        kind: ImageKind::Sketch,
        width: w,
        height: h,
        frames: vec![ImageFrame {
            rgba: rgba_img.into_raw(),
            delay_ms: 0,
        }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        hdr_rgb: None,
        color_info: "SKETCH DOCUMENT".to_string(),
        bit_depth: "8-BIT/CH".to_string(),
        has_alpha: true,
        decode_notice: Some(format!("Rendered Sketch preview ({}).", pname)),
        extra_notes: vec![
            ("PAGES".into(), format!("{} ARTBOARD PAGES", page_count)),
            ("ASSETS".into(), format!("{} EMBEDDED IMAGES", image_count)),
        ],
    })
}

// =========================================================================
// 8. FIG (Xfig #FIG 3.x vector drawing OR Figma .fig ZIP container)
// =========================================================================
fn decode_fig(bytes: &[u8]) -> Result<LoadedImage, String> {
    // A. Figma .fig (ZIP archive) -> Full Projects > Pages > Layers Kiwi parser + high-res renderer
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        if let Ok(loaded) = crate::viewers::figma_decode::decode_figma_zip(bytes) {
            return Ok(loaded);
        }
        if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) {
            let candidates = ["thumbnail.png", "previews/preview.png"];
            let mut chosen: Option<String> = None;
            for c in candidates {
                if archive.by_name(c).is_ok() {
                    chosen = Some(c.to_string());
                    break;
                }
            }
            if chosen.is_none() {
                for i in 0..archive.len() {
                    if let Ok(f) = archive.by_index(i) {
                        let n = f.name().to_ascii_lowercase();
                        if n.ends_with(".png") || n.ends_with(".jpg") {
                            chosen = Some(f.name().to_string());
                            break;
                        }
                    }
                }
            }
            if let Some(cname) = chosen {
                let mut buf = Vec::new();
                if archive
                    .by_name(&cname)
                    .and_then(|mut f| Ok(f.read_to_end(&mut buf)?))
                    .is_ok()
                {
                    if let Ok(dyn_img) = image::load_from_memory(&buf) {
                        let rgba = dyn_img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        return Ok(LoadedImage {
                            kind: ImageKind::Fig,
                            width: w,
                            height: h,
                            frames: vec![ImageFrame {
                                rgba: rgba.into_raw(),
                                delay_ms: 0,
                            }],
                            layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                            hdr_rgb: None,
                            color_info: "FIGMA DESIGN (.FIG)".to_string(),
                            bit_depth: "8-BIT/CH".to_string(),
                            has_alpha: true,
                            decode_notice: Some(format!(
                                "Rendered embedded Figma preview ({}).",
                                cname
                            )),
                            extra_notes: Vec::new(),
                        });
                    }
                }
            }
        }
    }

    // B. Xfig (#FIG 3.x) ASCII vector format
    let text = String::from_utf8_lossy(bytes);
    if !text.trim_start().starts_with("#FIG") {
        if let Some((w, h, rgba, tag)) = scan_largest_embedded_raster(bytes) {
            return Ok(LoadedImage {
                kind: ImageKind::Fig,
                width: w,
                height: h,
                frames: vec![ImageFrame { rgba, delay_ms: 0 }],
                layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                hdr_rgb: None,
                color_info: format!("FIG PREVIEW ({})", tag),
                bit_depth: "8-BIT/CH".to_string(),
                has_alpha: true,
                decode_notice: Some("Displayed embedded raster preview from .fig file.".into()),
                extra_notes: Vec::new(),
            });
        }
        return Err("Unrecognized .fig format (not Xfig #FIG or Figma ZIP)".into());
    }

    render_xfig_vector(&text)
}

fn render_xfig_vector(text: &str) -> Result<LoadedImage, String> {
    let mut polylines: Vec<(Vec<(f32, f32)>, bool, usize)> = Vec::new();
    let mut ellipses: Vec<(f32, f32, f32, f32, usize)> = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0usize;

    while i < lines.len() {
        let ln = lines[i].trim();
        if ln.is_empty() || ln.starts_with('#') {
            i += 1;
            continue;
        }
        let toks: Vec<&str> = ln.split_whitespace().collect();
        if toks.is_empty() {
            i += 1;
            continue;
        }
        match toks[0] {
            // Ellipse: 1 sub_type line_style thickness pen_color fill_color depth ... center_x center_y rx ry ...
            "1" if toks.len() >= 16 => {
                let col = toks[4].parse::<usize>().unwrap_or(0);
                let cx = toks[12].parse::<f32>().unwrap_or(0.0);
                let cy = toks[13].parse::<f32>().unwrap_or(0.0);
                let rx = toks[14].parse::<f32>().unwrap_or(100.0).abs();
                let ry = toks[15].parse::<f32>().unwrap_or(100.0).abs();
                ellipses.push((cx, cy, rx, ry, col));
                i += 1;
            }
            // Polyline / Box / Polygon: 2 sub_type ... pen_color ... npoints
            "2" if toks.len() >= 16 => {
                let sub = toks[1].parse::<u32>().unwrap_or(1);
                let col = toks[4].parse::<usize>().unwrap_or(0);
                let npts = toks[15].parse::<usize>().unwrap_or(0);
                let mut coords: Vec<f32> = Vec::new();
                i += 1;
                while i < lines.len() && coords.len() < npts * 2 {
                    for t in lines[i].split_whitespace() {
                        if let Ok(v) = t.parse::<f32>() {
                            coords.push(v);
                        }
                    }
                    i += 1;
                }
                let pts: Vec<(f32, f32)> = coords.chunks_exact(2).map(|c| (c[0], c[1])).collect();
                if pts.len() >= 2 {
                    polylines.push((pts, sub == 2 || sub == 3 || sub == 4, col));
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for (pts, _, _) in &polylines {
        for &(x, y) in pts {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    for &(cx, cy, rx, ry, _) in &ellipses {
        min_x = min_x.min(cx - rx);
        min_y = min_y.min(cy - ry);
        max_x = max_x.max(cx + rx);
        max_y = max_y.max(cy + ry);
    }
    if min_x >= max_x || min_y >= max_y {
        min_x = 0.0;
        min_y = 0.0;
        max_x = 1200.0;
        max_y = 900.0;
    }

    let pad = (max_x - min_x).max(max_y - min_y) * 0.06;
    min_x -= pad;
    min_y -= pad;
    max_x += pad;
    max_y += pad;

    let bw = (max_x - min_x).max(1.0);
    let bh = (max_y - min_y).max(1.0);
    let scale = 1200.0 / bw.max(bh);
    let w = ((bw * scale).ceil() as u32).clamp(128, 1600);
    let h = ((bh * scale).ceil() as u32).clamp(128, 1600);

    let mut pixmap = tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| "Failed to allocate Xfig pixmap".to_string())?;
    pixmap.fill(tiny_skia::Color::WHITE);

    let xfig_color = |idx: usize| -> tiny_skia::Color {
        match idx {
            1 => tiny_skia::Color::from_rgba8(0, 90, 230, 255),
            2 => tiny_skia::Color::from_rgba8(20, 175, 70, 255),
            3 => tiny_skia::Color::from_rgba8(0, 185, 210, 255),
            4 => tiny_skia::Color::from_rgba8(225, 45, 45, 255),
            5 => tiny_skia::Color::from_rgba8(205, 45, 195, 255),
            6 => tiny_skia::Color::from_rgba8(230, 190, 20, 255),
            7 => tiny_skia::Color::WHITE,
            _ => tiny_skia::Color::BLACK,
        }
    };

    let mut stroke = tiny_skia::Stroke::default();
    stroke.width = 2.0;

    for (pts, closed, col) in &polylines {
        let mut pb = tiny_skia::PathBuilder::new();
        for (idx, &(x, y)) in pts.iter().enumerate() {
            let px = (x - min_x) * scale;
            let py = (y - min_y) * scale;
            if idx == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if *closed {
            pb.close();
        }
        if let Some(path) = pb.finish() {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color(xfig_color(*col));
            paint.anti_alias = true;
            pixmap.stroke_path(
                &path,
                &paint,
                &stroke,
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }

    for &(cx, cy, rx, ry, col) in &ellipses {
        let rect = tiny_skia::Rect::from_ltrb(
            (cx - rx - min_x) * scale,
            (cy - ry - min_y) * scale,
            (cx + rx - min_x) * scale,
            (cy + ry - min_y) * scale,
        );
        if let Some(r) = rect {
            if let Some(path) = tiny_skia::PathBuilder::from_oval(r) {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color(xfig_color(col));
                paint.anti_alias = true;
                pixmap.stroke_path(
                    &path,
                    &paint,
                    &stroke,
                    tiny_skia::Transform::identity(),
                    None,
                );
            }
        }
    }

    Ok(LoadedImage {
        kind: ImageKind::Fig,
        width: w,
        height: h,
        frames: vec![ImageFrame {
            rgba: unpremultiply_rgba(pixmap.data()),
            delay_ms: 0,
        }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        hdr_rgb: None,
        color_info: "XFIG VECTOR".to_string(),
        bit_depth: "SCALABLE".to_string(),
        has_alpha: false,
        decode_notice: None,
        extra_notes: vec![(
            "OBJECTS".into(),
            format!("{} POLYLINES · {} ELLIPSES", polylines.len(), ellipses.len()),
        )],
    })
}

// =========================================================================
// 9. CDR / CMX (CorelDRAW / Corel Presentation Exchange)
// =========================================================================
fn decode_corel(bytes: &[u8]) -> Result<LoadedImage, String> {
    // Modern CorelDRAW X4+ is a ZIP container with metadata/thumbnails/thumbnail.png
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) {
            let mut best_name: Option<String> = None;
            for i in 0..archive.len() {
                if let Ok(f) = archive.by_index(i) {
                    let low = f.name().to_ascii_lowercase();
                    if low.contains("thumbnail") && (low.ends_with(".png") || low.ends_with(".bmp") || low.ends_with(".jpg")) {
                        best_name = Some(f.name().to_string());
                        break;
                    }
                    if best_name.is_none() && (low.ends_with(".png") || low.ends_with(".jpg")) {
                        best_name = Some(f.name().to_string());
                    }
                }
            }
            if let Some(name) = best_name {
                let mut buf = Vec::new();
                if archive
                    .by_name(&name)
                    .and_then(|mut f| Ok(f.read_to_end(&mut buf)?))
                    .is_ok()
                {
                    if let Ok(dyn_img) = image::load_from_memory(&buf) {
                        let rgba = dyn_img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        return Ok(LoadedImage {
                            kind: ImageKind::CorelDraw,
                            width: w,
                            height: h,
                            frames: vec![ImageFrame {
                                rgba: rgba.into_raw(),
                                delay_ms: 0,
                            }],
                            layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                            hdr_rgb: None,
                            color_info: "CORELDRAW CONTAINER".to_string(),
                            bit_depth: "8-BIT/CH".to_string(),
                            has_alpha: true,
                            decode_notice: Some(format!(
                                "Rendered embedded CorelDRAW preview ({}).",
                                name
                            )),
                            extra_notes: Vec::new(),
                        });
                    }
                }
            }
        }
    }

    // Legacy RIFF CDR / CMX: scan for embedded BMP / PNG / JPEG preview
    if let Some((w, h, rgba, tag)) = scan_largest_embedded_raster(bytes) {
        return Ok(LoadedImage {
            kind: ImageKind::CorelDraw,
            width: w,
            height: h,
            frames: vec![ImageFrame { rgba, delay_ms: 0 }],
            layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
            hdr_rgb: None,
            color_info: format!("COREL PREVIEW ({})", tag),
            bit_depth: "8-BIT/CH".to_string(),
            has_alpha: true,
            decode_notice: Some(format!(
                "Rendered embedded {} preview from CorelDRAW/CMX container.",
                tag
            )),
            extra_notes: Vec::new(),
        });
    }

    Err("CorelDRAW/CMX file does not contain an embedded preview image".into())
}

// =========================================================================
// 10. AFDESIGN / AFPHOTO / AFPUB (Affinity Suite)
// =========================================================================
fn decode_affinity(bytes: &[u8], path: &Path) -> Result<LoadedImage, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("afdesign")
        .to_ascii_uppercase();
    if let Some((w, h, rgba, tag)) = scan_largest_embedded_raster(bytes) {
        return Ok(LoadedImage {
            kind: ImageKind::Affinity,
            width: w,
            height: h,
            frames: vec![ImageFrame { rgba, delay_ms: 0 }],
            layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
            hdr_rgb: None,
            color_info: format!("AFFINITY {} ({})", ext, tag),
            bit_depth: "8-BIT/CH".to_string(),
            has_alpha: true,
            decode_notice: Some(format!(
                "Rendered embedded {} preview from Affinity document.",
                tag
            )),
            extra_notes: vec![("SUITE".into(), "SERIF AFFINITY".into())],
        });
    }
    Err(format!(
        "Affinity .{} file has no uncompressed embedded preview stream",
        ext.to_ascii_lowercase()
    ))
}

// =========================================================================
// 11. WMF / EMF (Windows Metafile / Enhanced Metafile)
// =========================================================================
fn decode_metafile(path: &Path, bytes: &[u8]) -> Result<LoadedImage, String> {
    // 0. Pure-Rust EMF / EMF+ / WMF -> SVG conversion (`emf-core`, with automatic `wmf-core` fallback),
    //    rendered through `resvg` for crisp vector fidelity and infinite Hi-DPI zoom!
    let bytes_owned = bytes.to_vec();
    if let Ok(Ok(svg_bytes)) = std::panic::catch_unwind(move || {
        emf_core::converter::convert_to_svg(bytes_owned.as_slice())
    }) {
        if !svg_bytes.is_empty() {
            if let Ok(mut img) = decode_svg(path, &svg_bytes) {
                img.kind = ImageKind::Metafile;
                img.color_info = "METAFILE VECTOR (EMF/WMF -> SVG)".to_string();
                img.extra_notes.push(("ENGINE".into(), "EMF-CORE -> RESVG".into()));
                return Ok(img);
            }
        }
    }

    // 1. Fallback: check for embedded PNG/JPEG/BMP raster records inside EMF/WMF
    if let Some((w, h, rgba, tag)) = scan_largest_embedded_raster(bytes) {
        return Ok(LoadedImage {
            kind: ImageKind::Metafile,
            width: w,
            height: h,
            frames: vec![ImageFrame { rgba, delay_ms: 0 }],
            layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
            hdr_rgb: None,
            color_info: format!("METAFILE ({})", tag),
            bit_depth: "8-BIT/CH".to_string(),
            has_alpha: true,
            decode_notice: Some(format!(
                "Rendered embedded {} image from Windows Metafile.",
                tag
            )),
            extra_notes: Vec::new(),
        });
    }

    // 2. Parse Enhanced Metafile (EMF) records (EMR_HEADER = 1, magic " EMF" at offset 40)
    if bytes.len() >= 88 && &bytes[40..44] == b" EMF" {
        let left = i32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as f32;
        let top = i32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as f32;
        let right = i32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as f32;
        let bottom = i32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as f32;
        let bw = (right - left).abs().max(100.0);
        let bh = (bottom - top).abs().max(100.0);
        let scale = (1024.0 / bw.max(bh)).clamp(0.25, 4.0);
        let w = ((bw * scale).ceil() as u32).clamp(128, 1600);
        let h = ((bh * scale).ceil() as u32).clamp(128, 1600);

        let mut pixmap = tiny_skia::Pixmap::new(w, h)
            .ok_or_else(|| "Failed to allocate EMF pixmap".to_string())?;
        pixmap.fill(tiny_skia::Color::WHITE);

        let mut paint = tiny_skia::Paint::default();
        paint.set_color(tiny_skia::Color::BLACK);
        paint.anti_alias = true;
        let mut stroke = tiny_skia::Stroke::default();
        stroke.width = 2.0;

        let mut pos = 0usize;
        let mut rec_count = 0usize;
        let mut cur_pt = (0.0f32, 0.0f32);
        while pos + 8 <= bytes.len() {
            let rec_type = u32::from_le_bytes([
                bytes[pos],
                bytes[pos + 1],
                bytes[pos + 2],
                bytes[pos + 3],
            ]);
            let rec_size = u32::from_le_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]) as usize;
            if rec_size < 8 || pos + rec_size > bytes.len() {
                break;
            }
            rec_count += 1;
            let rec = &bytes[pos..pos + rec_size];
            match rec_type {
                // EMR_MOVETOEX (27)
                27 if rec.len() >= 16 => {
                    let x = i32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]) as f32;
                    let y = i32::from_le_bytes([rec[12], rec[13], rec[14], rec[15]]) as f32;
                    cur_pt = ((x - left) * scale, (y - top) * scale);
                }
                // EMR_LINETO (54)
                54 if rec.len() >= 16 => {
                    let x = i32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]) as f32;
                    let y = i32::from_le_bytes([rec[12], rec[13], rec[14], rec[15]]) as f32;
                    let nx = (x - left) * scale;
                    let ny = (y - top) * scale;
                    let mut pb = tiny_skia::PathBuilder::new();
                    pb.move_to(cur_pt.0, cur_pt.1);
                    pb.line_to(nx, ny);
                    if let Some(path) = pb.finish() {
                        pixmap.stroke_path(
                            &path,
                            &paint,
                            &stroke,
                            tiny_skia::Transform::identity(),
                            None,
                        );
                    }
                    cur_pt = (nx, ny);
                }
                // EMR_RECTANGLE (43) / EMR_ELLIPSE (42)
                42 | 43 if rec.len() >= 24 => {
                    let rl = (i32::from_le_bytes([rec[8], rec[9], rec[10], rec[11]]) as f32 - left) * scale;
                    let rt = (i32::from_le_bytes([rec[12], rec[13], rec[14], rec[15]]) as f32 - top) * scale;
                    let rr = (i32::from_le_bytes([rec[16], rec[17], rec[18], rec[19]]) as f32 - left) * scale;
                    let rb = (i32::from_le_bytes([rec[20], rec[21], rec[22], rec[23]]) as f32 - top) * scale;
                    if let Some(r) = tiny_skia::Rect::from_ltrb(rl.min(rr), rt.min(rb), rl.max(rr), rt.max(rb)) {
                        let path = if rec_type == 42 {
                            tiny_skia::PathBuilder::from_oval(r)
                        } else {
                            Some(tiny_skia::PathBuilder::from_rect(r))
                        };
                        if let Some(p) = path {
                            pixmap.stroke_path(
                                &p,
                                &paint,
                                &stroke,
                                tiny_skia::Transform::identity(),
                                None,
                            );
                        }
                    }
                }
                // EMR_EOF (14)
                14 => break,
                _ => {}
            }
            pos += rec_size;
        }

        return Ok(LoadedImage {
            kind: ImageKind::Metafile,
            width: w,
            height: h,
            frames: vec![ImageFrame {
                rgba: unpremultiply_rgba(pixmap.data()),
                delay_ms: 0,
            }],
            layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
            hdr_rgb: None,
            color_info: "ENHANCED METAFILE (EMF)".to_string(),
            bit_depth: "VECTOR".to_string(),
            has_alpha: false,
            decode_notice: None,
            extra_notes: vec![
                ("BOUNDS".into(), format!("{:.0}×{:.0} PX", bw, bh)),
                ("RECORDS".into(), format!("{} EMR RECORDS", rec_count)),
            ],
        });
    }

    Err("Windows Metafile (WMF/EMF) contains no decodable preview or EMF vector records".into())
}

// =========================================================================
// Shared Helpers
// =========================================================================

fn unpremultiply_rgba(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
    out
}

/// Scan a binary design container (Affinity, CorelDRAW, EPS, Figma, WMF/EMF) for the largest embedded PNG or JPEG preview.
fn scan_largest_embedded_raster(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>, &'static str)> {
    let mut best: Option<(u32, u32, Vec<u8>, &'static str)> = None;

    // 1. Scan for embedded PNG streams (\x89PNG\r\n\x1a\n ... IEND)
    let png_sig = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let iend_sig = [b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];
    let mut i = 0usize;
    while i + 32 < bytes.len() {
        if bytes[i..].starts_with(&png_sig) {
            if let Some(rel_end) = bytes[i + 8..]
                .windows(8)
                .position(|w| w == iend_sig)
            {
                let end = (i + 8 + rel_end + 8).min(bytes.len());
                if let Ok(dyn_img) =
                    image::load_from_memory_with_format(&bytes[i..end], image::ImageFormat::Png)
                {
                    let rgba = dyn_img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    if w >= 32 && h >= 32 && best.as_ref().map_or(true, |b| w * h > b.0 * b.1) {
                        best = Some((w, h, rgba.into_raw(), "PNG"));
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    // 2. Scan for embedded JPEG streams (FF D8 FF ... FF D9) if no large PNG found
    if best.as_ref().map_or(true, |b| b.0 < 256) {
        let mut j = 0usize;
        while j + 16 < bytes.len() {
            if bytes[j] == 0xFF && bytes[j + 1] == 0xD8 && bytes[j + 2] == 0xFF {
                let mut k = j + 3;
                let max_end = (j + 4_000_000).min(bytes.len());
                while k + 1 < max_end {
                    if bytes[k] == 0xFF && bytes[k + 1] == 0xD9 {
                        let end = k + 2;
                        if end - j > 2048 {
                            if let Ok(dyn_img) = image::load_from_memory_with_format(
                                &bytes[j..end],
                                image::ImageFormat::Jpeg,
                            ) {
                                let rgba = dyn_img.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                if w >= 64
                                    && h >= 64
                                    && best.as_ref().map_or(true, |b| w * h > b.0 * b.1)
                                {
                                    best = Some((w, h, rgba.into_raw(), "JPEG"));
                                }
                            }
                        }
                        break;
                    }
                    k += 1;
                }
                j += 4;
            } else {
                j += 1;
            }
        }
    }

    best
}

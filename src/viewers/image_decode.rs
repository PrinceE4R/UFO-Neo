use crate::detector::ImageKind;
use image::{AnimationDecoder, DynamicImage, GenericImageView, ImageFormat, RgbaImage};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{Cursor, Read};
use std::path::Path;
use zenpixels_convert::PixelConvertExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToneMapMode {
    Aces,
    Reinhard,
    Linear,
}

impl ToneMapMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Aces => "ACES",
            Self::Reinhard => "REINHARD",
            Self::Linear => "LINEAR",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelView {
    Rgb,
    Red,
    Green,
    Blue,
    Luma,
}

impl ChannelView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Red => "R",
            Self::Green => "G",
            Self::Blue => "B",
            Self::Luma => "LUMA",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImageFrame {
    pub rgba: Vec<u8>,
    pub delay_ms: u32,
}

#[derive(Debug, Clone)]
pub struct ImageLayer {
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub width: u32,
    pub height: u32,
    /// Per-layer RGBA buffer (used by ORA live compositing; PSD uses raw_psd_bytes).
    pub rgba: Option<Vec<u8>>,
    /// Index in PSD layer stack (0 = bottom).
    pub psd_index: Option<usize>,
    /// True if toggling visibility can re-composite pixels live.
    pub toggleable: bool,
}

pub struct LoadedImage {
    pub kind: ImageKind,
    pub width: u32,
    pub height: u32,
    pub color_info: String,
    pub bit_depth: String,
    pub has_alpha: bool,
    /// Linear float RGB pixels for EXR / HDR (length = width * height).
    pub hdr_rgb: Option<Vec<[f32; 3]>>,
    /// Decoded RGBA8 frames (1 frame for static images, N frames for animated GIF/WebP).
    pub frames: Vec<ImageFrame>,
    /// Layer stack for PSD / ORA / KRA (ordered top-to-bottom for UI display).
    pub layers: Vec<ImageLayer>,
    /// Fast downsampled linear float RGB preview (max 1024px) for 120fps live EV/Gamma/ToneMap dragging.
    pub hdr_preview_rgb: Option<(u32, u32, Vec<[f32; 3]>)>,
    /// Original PSD bytes kept for instant `flatten_layers_rgba` re-compositing.
    pub raw_psd_bytes: Option<Vec<u8>>,
    /// Parsed SVG tree kept alive for infinite-resolution viewport vector re-rasterization on zoom.
    pub svg_tree: Option<std::sync::Arc<resvg::usvg::Tree>>,
    /// Logical SVG viewBox dimensions (width, height).
    pub svg_viewbox: Option<(f32, f32)>,
    /// Parsed Figma project document (Projects > Pages > Layers) for live page/layer switching.
    pub figma_doc: Option<crate::viewers::figma_decode::FigmaDocument>,
    /// Optional container/codec notes (for Camera RAW, GPU textures, etc.).
    pub extra_notes: Vec<(String, String)>,
    /// Warning/info banner if decoded via embedded preview or header-only fallback.
    pub decode_notice: Option<String>,
}

impl LoadedImage {
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    pub fn is_hdr(&self) -> bool {
        self.hdr_rgb.is_some()
    }

    pub fn has_layers(&self) -> bool {
        !self.layers.is_empty()
    }

    pub fn current_rgba(&self, frame_idx: usize) -> Option<&[u8]> {
        if self.frames.is_empty() {
            return None;
        }
        let idx = frame_idx % self.frames.len();
        Some(&self.frames[idx].rgba)
    }

    /// Switch active page in a Figma `.fig` document and rebuild layer list + rendered canvas.
    pub fn switch_figma_page(&mut self, page_idx: usize) {
        if let Some(ref mut fdoc) = self.figma_doc {
            if page_idx < fdoc.pages.len() {
                fdoc.active_page = page_idx;
                let (w, h, rgba) = fdoc.render_active_page();
                self.width = w;
                self.height = h;
                self.layers = fdoc.build_ui_layers();
                if let Some(f0) = self.frames.first_mut() {
                    f0.rgba = rgba;
                } else {
                    self.frames.push(ImageFrame { rgba, delay_ms: 0 });
                }
            }
        }
    }

    /// Re-composite visible layers for PSD, ORA, or Figma `.fig` into `frames[0].rgba`.
    pub fn recomposite_layers(&mut self) {
        if !self.has_layers() {
            return;
        }
        if let Some(ref mut fdoc) = self.figma_doc {
            let (w, h, rgba) = fdoc.render_active_page_with_visibility(&self.layers);
            self.width = w;
            self.height = h;
            if let Some(f0) = self.frames.first_mut() {
                f0.rgba = rgba;
            }
            return;
        }
        if self.kind == ImageKind::Svg {
            if let Some(ref svg_bytes) = self.raw_psd_bytes {
                if let Some((new_tree, rgba)) = crate::viewers::vector_decode::recomposite_svg_with_layers(
                    svg_bytes,
                    &self.layers,
                    self.width,
                    self.height,
                ) {
                    self.svg_tree = Some(new_tree);
                    if let Some(f0) = self.frames.first_mut() {
                        f0.rgba = rgba;
                    }
                }
            }
            return;
        }
        if let Some(ref psd_bytes) = self.raw_psd_bytes {
            if let Ok(psd) = psd::Psd::from_bytes(psd_bytes) {
                let total = psd.layers().len();
                let mut vis = vec![true; total];
                for layer in &self.layers {
                    if let Some(idx) = layer.psd_index {
                        if idx < total {
                            vis[idx] = layer.visible;
                        }
                    }
                }
                let any_visible = vis.iter().any(|&v| v);
                let pixels = if !any_visible {
                    vec![0u8; (self.width as usize) * (self.height as usize) * 4]
                } else {
                    psd.flatten_layers_rgba(&|(idx, _)| vis.get(idx).copied().unwrap_or(true))
                        .unwrap_or_else(|_| psd.rgba())
                };
                if let Some(f0) = self.frames.first_mut() {
                    f0.rgba = pixels;
                }
            }
            return;
        }

        // ORA / generic RGBA layer stack compositing (layers stored top-to-bottom, composite bottom-to-top)
        let has_layer_pixels = self.layers.iter().any(|l| l.rgba.is_some());
        if has_layer_pixels {
            let w = self.width as usize;
            let h = self.height as usize;
            let mut canvas = vec![0u8; w * h * 4];
            for layer in self.layers.iter().rev() {
                if !layer.visible || layer.opacity <= 0.001 {
                    continue;
                }
                if let Some(ref src) = layer.rgba {
                    blend_layer_over(
                        &mut canvas,
                        w,
                        h,
                        src,
                        layer.width as usize,
                        layer.height as usize,
                        layer.offset_x,
                        layer.offset_y,
                        layer.opacity,
                    );
                }
            }
            if let Some(f0) = self.frames.first_mut() {
                f0.rgba = canvas;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blend_layer_over(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    src: &[u8],
    src_w: usize,
    src_h: usize,
    off_x: i32,
    off_y: i32,
    opacity: f32,
) {
    for sy in 0..src_h {
        let dy = sy as i32 + off_y;
        if dy < 0 || dy >= dst_h as i32 {
            continue;
        }
        let dy = dy as usize;
        for sx in 0..src_w {
            let dx = sx as i32 + off_x;
            if dx < 0 || dx >= dst_w as i32 {
                continue;
            }
            let dx = dx as usize;
            let si = (sy * src_w + sx) * 4;
            if si + 3 >= src.len() {
                continue;
            }
            let sa = (src[si + 3] as f32 / 255.0) * opacity;
            if sa <= 0.001 {
                continue;
            }
            let di = (dy * dst_w + dx) * 4;
            let da = dst[di + 3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a <= 0.0001 {
                continue;
            }
            for c in 0..3 {
                let sc = src[si + c] as f32;
                let dc = dst[di + c] as f32;
                let out_c = (sc * sa + dc * da * (1.0 - sa)) / out_a;
                dst[di + c] = out_c.clamp(0.0, 255.0) as u8;
            }
            dst[di + 3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
        }
    }
}

/// Decode any Section 2 raster image format into a `LoadedImage`.
pub fn decode_image_file(
    path: &Path,
    bytes: &[u8],
    kind: ImageKind,
) -> Result<LoadedImage, String> {
    // ArtCraft defensive viewer pattern: isolate every decoder behind catch_unwind so
    // malformed or hostile files never crash the host window.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_image_file_inner(path, bytes, kind)
    }))
    .unwrap_or_else(|_| Err(format!("Decoder panicked on malformed {} file", kind.display_name())))
}

fn decode_image_file_inner(
    path: &Path,
    bytes: &[u8],
    kind: ImageKind,
) -> Result<LoadedImage, String> {
    if kind.is_vector() {
        return crate::viewers::vector_decode::decode_vector_file(path, bytes, kind);
    }
    match kind {
        ImageKind::Gif => decode_gif(bytes),
        ImageKind::Webp => decode_webp(bytes),
        ImageKind::Exr | ImageKind::Hdr => decode_hdr_image(bytes, kind),
        ImageKind::Psd => decode_psd(bytes),
        ImageKind::Ora => decode_ora(bytes),
        ImageKind::Kra => decode_kra(bytes),
        ImageKind::Avif => decode_avif(bytes),
        ImageKind::Jxl => decode_jxl(bytes),
        ImageKind::Jpeg2000 => decode_jpeg2000(bytes),
        ImageKind::Astc => decode_astc_file(bytes),
        ImageKind::Pvr => decode_pvr_file(bytes),
        ImageKind::Dds => decode_dds_with_dx10(bytes),
        ImageKind::Pcx => decode_pcx(bytes),
        ImageKind::Ktx => decode_ktx(bytes),
        ImageKind::CameraRaw => decode_camera_raw(bytes),
        ImageKind::Xcf | ImageKind::GpuTexture | ImageKind::NextGenImage => {
            decode_fallback_or_preview(bytes, kind)
        }
        _ => decode_standard_image(bytes, kind),
    }
}


/// Decode AVIF (8/10/12-bit, alpha, HDR, animated) via `zenavif` + `zenpixels-convert`.
fn decode_avif(bytes: &[u8]) -> Result<LoadedImage, String> {
    // Try animated AVIF first if it contains multiple frames
    if let Ok(anim) = zenavif::decode_animation(bytes) {
        if anim.frames.len() > 1 {
            let mut frames = Vec::with_capacity(anim.frames.len());
            let mut w = 0u32;
            let mut h = 0u32;
            for f in &anim.frames {
                let rgba = f
                    .pixels
                    .to_rgba8()
                    .map_err(|e| format!("AVIF RGBA8 convert error: {}", e))?;
                w = rgba.width();
                h = rgba.height();
                frames.push(ImageFrame {
                    rgba: rgba
                        .as_view()
                        .to_contiguous_bytes()
                        .map_err(|e| format!("AVIF anim buffer error: {}", e))?
                        .into_owned(),
                    delay_ms: f.duration_ms.max(20),
                });
            }
            return Ok(LoadedImage {
                kind: ImageKind::Avif,
                width: w,
                height: h,
                color_info: format!("AVIF ANIM ({} FRAMES)", frames.len()),
                bit_depth: "32-BIT RGBA".into(),
                has_alpha: true,
                hdr_rgb: None,
                frames,
                layers: Vec::new(),
                raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                extra_notes: Vec::new(),
                decode_notice: None,
            });
        }
    }

    let decoded = zenavif::decode(bytes).map_err(|e| format!("AVIF decode error: {}", e))?;
    let rgba = decoded
        .to_rgba8()
        .map_err(|e| format!("AVIF RGBA8 convert error: {}", e))?;
    let w = rgba.width();
    let h = rgba.height();
    let pixels = rgba
        .as_view()
        .to_contiguous_bytes()
        .map_err(|e| format!("AVIF buffer error: {}", e))?
        .into_owned();
    Ok(LoadedImage {
        kind: ImageKind::Avif,
        width: w,
        height: h,
        color_info: "AVIF AV1 RGBA8".into(),
        bit_depth: "32-BIT RGBA".into(),
        has_alpha: true,
        hdr_rgb: None,
        frames: vec![ImageFrame {
            rgba: pixels,
            delay_ms: 0,
        }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes: Vec::new(),
        decode_notice: None,
    })
}

/// Decode JPEG XL (.jxl) via `jxl-oxide`.
fn decode_jxl(bytes: &[u8]) -> Result<LoadedImage, String> {
    let decoder = jxl_oxide::integration::JxlDecoder::new(Cursor::new(bytes))
        .map_err(|e| format!("JPEG XL decode error: {}", e))?;
    let dyn_img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("JPEG XL image convert error: {}", e))?;
    Ok(loaded_from_dynamic(dyn_img, ImageKind::Jxl, None, Vec::new()))
}

/// Decode JPEG 2000 (.jp2 / .j2k) via `jpeg2k` (openjp2).
fn decode_jpeg2000(bytes: &[u8]) -> Result<LoadedImage, String> {
    let jp2 = jpeg2k::Image::from_bytes(bytes)
        .map_err(|e| format!("JPEG 2000 decode error: {}", e))?;
    let dyn_img: DynamicImage = (&jp2)
        .try_into()
        .map_err(|e| format!("JPEG 2000 convert error: {}", e))?;
    Ok(loaded_from_dynamic(dyn_img, ImageKind::Jpeg2000, None, Vec::new()))
}

/// Convert `texture2ddecoder`'s BGRA32 `u32` slice into RGBA8 bytes.
fn bgra32_to_rgba8(buf: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(buf.len() * 4);
    for &px in buf {
        out.push(((px >> 16) & 0xFF) as u8);
        out.push(((px >> 8) & 0xFF) as u8);
        out.push((px & 0xFF) as u8);
        out.push(((px >> 24) & 0xFF) as u8);
    }
    out
}

/// Decode standalone `.astc` GPU texture files via `texture2ddecoder`.
fn decode_astc_file(bytes: &[u8]) -> Result<LoadedImage, String> {
    if bytes.len() < 16 || bytes[0..4] != [0x13, 0xAB, 0xA1, 0x5C] {
        return Err("Invalid ASTC header".into());
    }
    let bx = bytes[4] as usize;
    let by = bytes[5] as usize;
    let w = (bytes[7] as usize) | ((bytes[8] as usize) << 8) | ((bytes[9] as usize) << 16);
    let h = (bytes[10] as usize) | ((bytes[11] as usize) << 8) | ((bytes[12] as usize) << 16);
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err("Invalid ASTC dimensions".into());
    }
    let mut bgra = vec![0u32; w * h];
    texture2ddecoder::decode_astc(&bytes[16..], w, h, bx, by, &mut bgra)
        .map_err(|e| format!("ASTC {}x{} decode error: {}", bx, by, e))?;

    Ok(LoadedImage {
        kind: ImageKind::Astc,
        width: w as u32,
        height: h as u32,
        color_info: format!("ASTC {}x{}", bx, by),
        bit_depth: "GPU BLOCK".into(),
        has_alpha: true,
        hdr_rgb: None,
        frames: vec![ImageFrame {
            rgba: bgra32_to_rgba8(&bgra),
            delay_ms: 0,
        }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes: Vec::new(),
        decode_notice: None,
    })
}

/// Decode PowerVR PVRv3 (`.pvr`) GPU textures via `texture2ddecoder`.
fn decode_pvr_file(bytes: &[u8]) -> Result<LoadedImage, String> {
    if bytes.len() < 52 || &bytes[0..4] != b"PVR\x03" {
        return Err("Unsupported PVR version (requires PVRv3)".into());
    }
    let pix_fmt = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let h = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
    let w = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
    let meta_size = u32::from_le_bytes(bytes[48..52].try_into().unwrap()) as usize;
    let data_off = 52 + meta_size;
    if data_off >= bytes.len() || w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err("Invalid PVRv3 dimensions or payload".into());
    }
    let data = &bytes[data_off..];
    let mut bgra = vec![0u32; w * h];
    let fmt_name = match pix_fmt {
        0 | 1 => {
            texture2ddecoder::decode_pvrtc_2bpp(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
            "PVRTC 2BPP"
        }
        2 | 3 => {
            texture2ddecoder::decode_pvrtc_4bpp(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
            "PVRTC 4BPP"
        }
        6 => {
            texture2ddecoder::decode_etc1(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
            "ETC1"
        }
        22 => {
            texture2ddecoder::decode_etc2_rgb(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
            "ETC2 RGB"
        }
        23 => {
            texture2ddecoder::decode_etc2_rgba8(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
            "ETC2 RGBA8"
        }
        27 => {
            texture2ddecoder::decode_astc(data, w, h, 4, 4, &mut bgra).map_err(|e| e.to_string())?;
            "ASTC 4x4"
        }
        31 => {
            texture2ddecoder::decode_astc(data, w, h, 6, 6, &mut bgra).map_err(|e| e.to_string())?;
            "ASTC 6x6"
        }
        34 => {
            texture2ddecoder::decode_astc(data, w, h, 8, 8, &mut bgra).map_err(|e| e.to_string())?;
            "ASTC 8x8"
        }
        _ => {
            return Err(format!("Unsupported PVRv3 pixel format ID {}", pix_fmt));
        }
    };

    Ok(LoadedImage {
        kind: ImageKind::Pvr,
        width: w as u32,
        height: h as u32,
        color_info: format!("PVRv3 {}", fmt_name),
        bit_depth: "GPU BLOCK".into(),
        has_alpha: true,
        hdr_rgb: None,
        frames: vec![ImageFrame {
            rgba: bgra32_to_rgba8(&bgra),
            delay_ms: 0,
        }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes: Vec::new(),
        decode_notice: None,
    })
}

/// Decode DDS files, falling back to `texture2ddecoder` for DX10 BC4/BC5/BC6H/BC7 textures.
fn decode_dds_with_dx10(bytes: &[u8]) -> Result<LoadedImage, String> {
    if let Ok(loaded) = decode_standard_image(bytes, ImageKind::Dds) {
        return Ok(loaded);
    }
    if bytes.len() >= 148 && &bytes[0..4] == b"DDS " && &bytes[84..88] == b"DX10" {
        let h = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let w = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
        let dxgi = u32::from_le_bytes(bytes[128..132].try_into().unwrap());
        let data = &bytes[148..];
        let mut bgra = vec![0u32; w * h];
        let label = match dxgi {
            70..=72 => {
                texture2ddecoder::decode_bc1(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
                "DDS DX10 BC1"
            }
            76..=78 => {
                texture2ddecoder::decode_bc3(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
                "DDS DX10 BC3"
            }
            79..=81 => {
                texture2ddecoder::decode_bc4(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
                "DDS DX10 BC4"
            }
            82..=84 => {
                texture2ddecoder::decode_bc5(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
                "DDS DX10 BC5"
            }
            94..=96 => {
                texture2ddecoder::decode_bc6_unsigned(data, w, h, &mut bgra)
                    .map_err(|e| e.to_string())?;
                "DDS DX10 BC6H"
            }
            97..=99 => {
                texture2ddecoder::decode_bc7(data, w, h, &mut bgra).map_err(|e| e.to_string())?;
                "DDS DX10 BC7"
            }
            _ => return Err(format!("Unsupported DDS DXGI format {}", dxgi)),
        };
        return Ok(LoadedImage {
            kind: ImageKind::Dds,
            width: w as u32,
            height: h as u32,
            color_info: label.into(),
            bit_depth: "GPU BLOCK".into(),
            has_alpha: true,
            hdr_rgb: None,
            frames: vec![ImageFrame {
                rgba: bgra32_to_rgba8(&bgra),
                delay_ms: 0,
            }],
            layers: Vec::new(),
            raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
            extra_notes: Vec::new(),
            decode_notice: None,
        });
    }
    Err("Could not decode DDS texture".into())
}

fn decode_standard_image(bytes: &[u8], kind: ImageKind) -> Result<LoadedImage, String> {
    let dyn_img = image::load_from_memory(bytes)
        .map_err(|e| format!("Could not decode {}: {}", kind.display_name(), e))?;
    Ok(loaded_from_dynamic(dyn_img, kind, None, Vec::new()))
}

fn loaded_from_dynamic(
    dyn_img: DynamicImage,
    kind: ImageKind,
    notice: Option<String>,
    extra_notes: Vec<(String, String)>,
) -> LoadedImage {
    let (w, h) = dyn_img.dimensions();
    let color = dyn_img.color();
    let has_alpha = color.has_alpha();
    let color_info = format!("{:?}", color).to_uppercase();
    let bit_depth = format!("{}-BIT", color.bits_per_pixel());
    let rgba = dyn_img.to_rgba8().into_raw();
    LoadedImage {
        kind,
        width: w,
        height: h,
        color_info,
        bit_depth,
        has_alpha,
        hdr_rgb: None,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes,
        decode_notice: notice,
    }
}

fn decode_gif(bytes: &[u8]) -> Result<LoadedImage, String> {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
        .map_err(|e| format!("GIF decode error: {}", e))?;
    let mut frames = Vec::new();
    let mut w = 0u32;
    let mut h = 0u32;

    for frame_res in decoder.into_frames() {
        let frame = frame_res.map_err(|e| format!("GIF frame error: {}", e))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = if den == 0 { 100 } else { (num / den).max(20) };
        let buf = frame.into_buffer();
        w = buf.width();
        h = buf.height();
        frames.push(ImageFrame {
            rgba: buf.into_raw(),
            delay_ms,
        });
    }

    if frames.is_empty() {
        return decode_standard_image(bytes, ImageKind::Gif);
    }

    Ok(LoadedImage {
        kind: ImageKind::Gif,
        width: w,
        height: h,
        color_info: format!("RGBA8 ({} FRAMES)", frames.len()),
        bit_depth: "8-BIT INDEXED".into(),
        has_alpha: true,
        hdr_rgb: None,
        frames,
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes: Vec::new(),
        decode_notice: None,
    })
}

fn decode_webp(bytes: &[u8]) -> Result<LoadedImage, String> {
    if let Ok(decoder) = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)) {
        if decoder.has_animation() {
            let mut frames = Vec::new();
            let mut w = 0u32;
            let mut h = 0u32;
            for frame_res in decoder.into_frames() {
                if let Ok(frame) = frame_res {
                    let (num, den) = frame.delay().numer_denom_ms();
                    let delay_ms = if den == 0 { 100 } else { (num / den).max(20) };
                    let buf = frame.into_buffer();
                    w = buf.width();
                    h = buf.height();
                    frames.push(ImageFrame {
                        rgba: buf.into_raw(),
                        delay_ms,
                    });
                }
            }
            if !frames.is_empty() {
                return Ok(LoadedImage {
                    kind: ImageKind::Webp,
                    width: w,
                    height: h,
                    color_info: format!("WEBP ANIM ({} FRAMES)", frames.len()),
                    bit_depth: "32-BIT RGBA".into(),
                    has_alpha: true,
                    hdr_rgb: None,
                    frames,
                    layers: Vec::new(),
                    raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                    extra_notes: Vec::new(),
                    decode_notice: None,
                });
            }
        }
    }
    decode_standard_image(bytes, ImageKind::Webp)
}

fn decode_hdr_image(bytes: &[u8], kind: ImageKind) -> Result<LoadedImage, String> {
    let dyn_img = image::load_from_memory(bytes)
        .map_err(|e| format!("HDR/EXR decode error: {}", e))?;
    let (w, h) = dyn_img.dimensions();
    let rgb32 = dyn_img.into_rgb32f();
    let mut hdr_rgb = Vec::with_capacity((w * h) as usize);
    let mut max_lum = 0.0f32;
    for px in rgb32.pixels() {
        let r = if px[0].is_finite() { px[0].max(0.0) } else { 0.0 };
        let g = if px[1].is_finite() { px[1].max(0.0) } else { 0.0 };
        let b = if px[2].is_finite() { px[2].max(0.0) } else { 0.0 };
        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if l > max_lum {
            max_lum = l;
        }
        hdr_rgb.push([r, g, b]);
    }

    let rgba = tonemap_hdr_rgba(&hdr_rgb, 0.0, 2.2, ToneMapMode::Aces, ChannelView::Rgb);
    let extra_notes = vec![
        ("DYNAMIC RANGE".into(), format!("PEAK {:.2} NITS (REL)", max_lum)),
        (
            "PROJECTION".into(),
            if w >= h * 2 - 4 && w <= h * 2 + 4 {
                "2:1 EQUIRECTANGULAR (3D READY)".into()
            } else {
                "LINEAR FLOAT HDR".into()
            },
        ),
    ];

    Ok(LoadedImage {
        kind,
        width: w,
        height: h,
        color_info: "LINEAR RGB32F HDR".into(),
        bit_depth: "96-BIT FLOAT".into(),
        has_alpha: false,
        hdr_preview_rgb: build_hdr_preview(&hdr_rgb, w, h, 1024),
        hdr_rgb: Some(hdr_rgb),
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes,
        decode_notice: None,
    })
}

fn decode_psd(bytes: &[u8]) -> Result<LoadedImage, String> {
    let psd_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| psd::Psd::from_bytes(bytes))).map_err(|_| "PSD parser panicked".to_string()).and_then(|r| r.map_err(|e| format!("{:?}", e)));
    match psd_res {
        Ok(psd) => {
            let w = psd.width();
            let h = psd.height();
            let color_info = format!("{:?}", psd.color_mode()).to_uppercase();
            let bit_depth = format!("{:?}", psd.depth()).to_uppercase();

            // Build layer list top-to-bottom (PSD stores index 0 = bottom)
            let mut layers = Vec::new();
            for (idx, layer) in psd.layers().iter().enumerate().rev() {
                let raw_name = layer.name().trim();
                let name = if raw_name.is_empty() {
                    format!("Layer {}", idx + 1)
                } else {
                    raw_name.to_string()
                };
                layers.push(ImageLayer {
                    name,
                    visible: true,
                    opacity: 1.0,
                    offset_x: 0,
                    offset_y: 0,
                    width: w,
                    height: h,
                    rgba: None,
                    psd_index: Some(idx),
                    toggleable: true,
                });
            }

            let rgba = if !layers.is_empty() {
                psd.flatten_layers_rgba(&|_| true)
                    .unwrap_or_else(|_| psd.rgba())
            } else {
                psd.rgba()
            };

            Ok(LoadedImage {
                kind: ImageKind::Psd,
                width: w,
                height: h,
                color_info: format!("PSD {} ({} LAYERS)", color_info, layers.len()),
                bit_depth,
                has_alpha: true,
                hdr_rgb: None,
                frames: vec![ImageFrame { rgba, delay_ms: 0 }],
                layers,
                raw_psd_bytes: Some(bytes.to_vec()),
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                extra_notes: Vec::new(),
                decode_notice: None,
            })
        }
        Err(e) => {
            // Fallback for PSB or unsupported PSD color modes: try embedded JPEG preview
            if let Some(preview) = extract_largest_jpeg(bytes) {
                if let Ok(dyn_img) = image::load_from_memory(&preview) {
                    return Ok(loaded_from_dynamic(
                        dyn_img,
                        ImageKind::Psd,
                        Some(format!(
                            "Rendered embedded preview (PSD/PSB parser note: {})",
                            e
                        )),
                        Vec::new(),
                    ));
                }
            }
            Err(format!("Could not decode PSD/PSB: {}", e))
        }
    }
}

fn decode_ora(bytes: &[u8]) -> Result<LoadedImage, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Invalid ORA archive: {}", e))?;

    let mut stack_xml = String::new();
    archive
        .by_name("stack.xml")
        .map_err(|_| "ORA archive missing stack.xml".to_string())?
        .read_to_string(&mut stack_xml)
        .map_err(|e| format!("Failed reading stack.xml: {}", e))?;

    let mut canvas_w = 0u32;
    let mut canvas_h = 0u32;
    let mut layer_specs: Vec<(String, String, i32, i32, f32, bool)> = Vec::new();

    let mut reader = Reader::from_str(&stack_xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if tag == "image" {
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.as_ref());
                        let v = String::from_utf8_lossy(&attr.value);
                        if k == "w" {
                            canvas_w = v.parse().unwrap_or(0);
                        } else if k == "h" {
                            canvas_h = v.parse().unwrap_or(0);
                        }
                    }
                } else if tag == "layer" {
                    let mut name = String::from("Layer");
                    let mut src = String::new();
                    let mut x = 0i32;
                    let mut y = 0i32;
                    let mut opacity = 1.0f32;
                    let mut visible = true;
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.as_ref());
                        let v = String::from_utf8_lossy(&attr.value);
                        match k.as_ref() {
                            "name" => name = v.to_string(),
                            "src" => src = v.to_string(),
                            "x" => x = v.parse().unwrap_or(0),
                            "y" => y = v.parse().unwrap_or(0),
                            "opacity" => opacity = v.parse().unwrap_or(1.0),
                            "visibility" => visible = v != "hidden",
                            _ => {}
                        }
                    }
                    if !src.is_empty() {
                        layer_specs.push((name, src, x, y, opacity, visible));
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let mut layers = Vec::new();
    for (name, src, x, y, opacity, visible) in layer_specs {
        if let Ok(mut entry) = archive.by_name(&src) {
            let mut png_bytes = Vec::new();
            if entry.read_to_end(&mut png_bytes).is_ok() {
                if let Ok(img) = image::load_from_memory(&png_bytes) {
                    let (lw, lh) = img.dimensions();
                    if canvas_w == 0 {
                        canvas_w = lw;
                    }
                    if canvas_h == 0 {
                        canvas_h = lh;
                    }
                    layers.push(ImageLayer {
                        name,
                        visible,
                        opacity: opacity.clamp(0.0, 1.0),
                        offset_x: x,
                        offset_y: y,
                        width: lw,
                        height: lh,
                        rgba: Some(img.to_rgba8().into_raw()),
                        psd_index: None,
                        toggleable: true,
                    });
                }
            }
        }
    }

    if canvas_w == 0 || canvas_h == 0 {
        // Fallback to mergedimage.png
        if let Ok(mut merged) = archive.by_name("mergedimage.png") {
            let mut mbytes = Vec::new();
            if merged.read_to_end(&mut mbytes).is_ok() {
                if let Ok(img) = image::load_from_memory(&mbytes) {
                    return Ok(loaded_from_dynamic(img, ImageKind::Ora, None, Vec::new()));
                }
            }
        }
        return Err("ORA file contained no decodable layers".into());
    }

    let mut loaded = LoadedImage {
        kind: ImageKind::Ora,
        width: canvas_w,
        height: canvas_h,
        color_info: format!("OPENRASTER ({} LAYERS)", layers.len()),
        bit_depth: "32-BIT RGBA".into(),
        has_alpha: true,
        hdr_rgb: None,
        frames: vec![ImageFrame {
            rgba: vec![0u8; (canvas_w as usize) * (canvas_h as usize) * 4],
            delay_ms: 0,
        }],
        layers,
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes: Vec::new(),
        decode_notice: None,
    };
    loaded.recomposite_layers();
    Ok(loaded)
}

fn decode_kra(bytes: &[u8]) -> Result<LoadedImage, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Invalid KRA archive: {}", e))?;

    let mut layers = Vec::new();
    if let Ok(mut doc) = archive.by_name("maindoc.xml") {
        let mut xml = String::new();
        if doc.read_to_string(&mut xml).is_ok() {
            let mut reader = Reader::from_str(&xml);
            let mut buf = Vec::new();
            loop {
                match reader.read_event_into(&mut buf) {
                    Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                        if e.name().as_ref() == b"layer" {
                            let mut name = String::from("Layer");
                            let mut visible = true;
                            let mut opacity = 1.0f32;
                            for attr in e.attributes().flatten() {
                                let k = String::from_utf8_lossy(attr.key.as_ref());
                                let v = String::from_utf8_lossy(&attr.value);
                                match k.as_ref() {
                                    "name" => name = v.to_string(),
                                    "visible" => visible = v != "0",
                                    "opacity" => {
                                        opacity = v.parse::<f32>().unwrap_or(255.0) / 255.0
                                    }
                                    _ => {}
                                }
                            }
                            layers.push(ImageLayer {
                                name,
                                visible,
                                opacity: opacity.clamp(0.0, 1.0),
                                offset_x: 0,
                                offset_y: 0,
                                width: 0,
                                height: 0,
                                rgba: None,
                                psd_index: None,
                                toggleable: false,
                            });
                        }
                    }
                    Ok(Event::Eof) => break,
                    Err(_) => break,
                    _ => {}
                }
                buf.clear();
            }
        }
    }

    for candidate in ["mergedimage.png", "preview.png"] {
        if let Ok(mut entry) = archive.by_name(candidate) {
            let mut img_bytes = Vec::new();
            if entry.read_to_end(&mut img_bytes).is_ok() {
                if let Ok(dyn_img) = image::load_from_memory(&img_bytes) {
                    let mut loaded = loaded_from_dynamic(
                        dyn_img,
                        ImageKind::Kra,
                        if candidate == "preview.png" {
                            Some("Rendered Krita preview.png".into())
                        } else {
                            None
                        },
                        Vec::new(),
                    );
                    loaded.layers = layers;
                    loaded.color_info = format!("KRITA ({} LAYERS)", loaded.layers.len());
                    return Ok(loaded);
                }
            }
        }
    }

    Err("KRA project does not contain mergedimage.png or preview.png".into())
}

/// Pure-Rust ZSoft PCX decoder (supports 8-bit paletted and 24-bit 3-plane RLE).
fn decode_pcx(bytes: &[u8]) -> Result<LoadedImage, String> {
    if bytes.len() < 128 || bytes[0] != 0x0A {
        return Err("Invalid PCX header".into());
    }
    let bpp = bytes[3];
    let xmin = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    let ymin = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
    let xmax = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
    let ymax = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
    let nplanes = bytes[65] as usize;
    let bytes_per_line = u16::from_le_bytes([bytes[66], bytes[67]]) as usize;

    let width = xmax.saturating_sub(xmin) + 1;
    let height = ymax.saturating_sub(ymin) + 1;
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return Err("Invalid PCX dimensions".into());
    }

    let scanline_len = nplanes * bytes_per_line;
    let mut decoded = vec![0u8; scanline_len * height];
    let mut pos = 128usize;
    let mut out = 0usize;

    while out < decoded.len() && pos < bytes.len() {
        let b = bytes[pos];
        pos += 1;
        if b >= 0xC0 {
            let count = (b & 0x3F) as usize;
            if pos >= bytes.len() {
                break;
            }
            let val = bytes[pos];
            pos += 1;
            for _ in 0..count {
                if out < decoded.len() {
                    decoded[out] = val;
                    out += 1;
                }
            }
        } else {
            decoded[out] = b;
            out += 1;
        }
    }

    let mut rgba = vec![255u8; width * height * 4];
    if bpp == 8 && nplanes == 3 {
        for y in 0..height {
            let row = &decoded[y * scanline_len..(y + 1) * scanline_len];
            for x in 0..width {
                let idx = (y * width + x) * 4;
                rgba[idx] = row[x];
                rgba[idx + 1] = row[bytes_per_line + x];
                rgba[idx + 2] = row[bytes_per_line * 2 + x];
                rgba[idx + 3] = 255;
            }
        }
    } else if bpp == 8 && nplanes == 1 {
        let palette = if bytes.len() >= 769 && bytes[bytes.len() - 769] == 0x0C {
            &bytes[bytes.len() - 768..]
        } else {
            &[]
        };
        for y in 0..height {
            let row = &decoded[y * scanline_len..(y + 1) * scanline_len];
            for x in 0..width {
                let idx = (y * width + x) * 4;
                let c = row[x] as usize;
                if palette.len() == 768 {
                    rgba[idx] = palette[c * 3];
                    rgba[idx + 1] = palette[c * 3 + 1];
                    rgba[idx + 2] = palette[c * 3 + 2];
                } else {
                    rgba[idx] = c as u8;
                    rgba[idx + 1] = c as u8;
                    rgba[idx + 2] = c as u8;
                }
                rgba[idx + 3] = 255;
            }
        }
    } else {
        return Err(format!("Unsupported PCX layout ({} bpp, {} planes)", bpp, nplanes));
    }

    Ok(LoadedImage {
        kind: ImageKind::Pcx,
        width: width as u32,
        height: height as u32,
        color_info: format!("PCX {}-PLANE", nplanes),
        bit_depth: format!("{}-BIT", (bpp as usize) * nplanes),
        has_alpha: false,
        hdr_rgb: None,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: Vec::new(),
        raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
        extra_notes: Vec::new(),
        decode_notice: None,
    })
}

/// Pure-Rust KTX1 / KTX2 header parser + uncompressed RGBA8/RGB8 decoder.
fn decode_ktx(bytes: &[u8]) -> Result<LoadedImage, String> {
    if bytes.len() >= 64 && &bytes[0..7] == b"\xABKTX 11" {
        let le = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) == 0x04030201;
        let read_u32 = |off: usize| -> u32 {
            let s = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
            if le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) }
        };
        let gl_format = read_u32(28);
        let w = read_u32(36);
        let h = read_u32(40).max(1);
        let kv_bytes = read_u32(60) as usize;
        let img_size_off = 64 + kv_bytes;
        if img_size_off + 4 <= bytes.len() && w > 0 && h > 0 && w <= 8192 && h <= 8192 {
            let data_off = img_size_off + 4;
            let px_count = (w as usize) * (h as usize);
            // GL_RGBA = 0x1908, GL_RGB = 0x1907
            if gl_format == 0x1908 && data_off + px_count * 4 <= bytes.len() {
                let rgba = bytes[data_off..data_off + px_count * 4].to_vec();
                return Ok(LoadedImage {
                    kind: ImageKind::Ktx,
                    width: w,
                    height: h,
                    color_info: "KTX1 RGBA8".into(),
                    bit_depth: "32-BIT".into(),
                    has_alpha: true,
                    hdr_rgb: None,
                    frames: vec![ImageFrame { rgba, delay_ms: 0 }],
                    layers: Vec::new(),
                    raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                    extra_notes: Vec::new(),
                    decode_notice: None,
                });
            } else if gl_format == 0x1907 && data_off + px_count * 3 <= bytes.len() {
                let mut rgba = Vec::with_capacity(px_count * 4);
                for ch in bytes[data_off..data_off + px_count * 3].chunks_exact(3) {
                    rgba.extend_from_slice(&[ch[0], ch[1], ch[2], 255]);
                }
                return Ok(LoadedImage {
                    kind: ImageKind::Ktx,
                    width: w,
                    height: h,
                    color_info: "KTX1 RGB8".into(),
                    bit_depth: "24-BIT".into(),
                    has_alpha: false,
                    hdr_rgb: None,
                    frames: vec![ImageFrame { rgba, delay_ms: 0 }],
                    layers: Vec::new(),
                    raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                    extra_notes: Vec::new(),
                    decode_notice: None,
                });
            }
        }
        // Try GPU block decompression for common KTX1 GL internal formats (BC1/BC3/BC7/ETC1/ETC2)
        let gl_internal = read_u32(32);
        let data_off = img_size_off + 4;
        if data_off < bytes.len() && w > 0 && h > 0 && w <= 8192 && h <= 8192 {
            let data = &bytes[data_off..];
            let mut bgra = vec![0u32; (w as usize) * (h as usize)];
            let decoded_name: Option<&str> = match gl_internal {
                0x83F0 | 0x83F1 | 0x8C4C | 0x8C4D => texture2ddecoder::decode_bc1(data, w as usize, h as usize, &mut bgra).ok().map(|_| "KTX1 BC1"),
                0x83F3 | 0x8C4F => texture2ddecoder::decode_bc3(data, w as usize, h as usize, &mut bgra).ok().map(|_| "KTX1 BC3"),
                0x8E8C | 0x8E8D => texture2ddecoder::decode_bc7(data, w as usize, h as usize, &mut bgra).ok().map(|_| "KTX1 BC7"),
                0x8D64 => texture2ddecoder::decode_etc1(data, w as usize, h as usize, &mut bgra).ok().map(|_| "KTX1 ETC1"),
                0x9274 | 0x9275 => texture2ddecoder::decode_etc2_rgb(data, w as usize, h as usize, &mut bgra).ok().map(|_| "KTX1 ETC2 RGB"),
                0x9278 | 0x9279 => texture2ddecoder::decode_etc2_rgba8(data, w as usize, h as usize, &mut bgra).ok().map(|_| "KTX1 ETC2 RGBA8"),
                _ => None,
            };
            if let Some(name) = decoded_name {
                return Ok(LoadedImage {
                    kind: ImageKind::Ktx,
                    width: w,
                    height: h,
                    color_info: name.into(),
                    bit_depth: "GPU BLOCK".into(),
                    has_alpha: true,
                    hdr_rgb: None,
                    frames: vec![ImageFrame { rgba: bgra32_to_rgba8(&bgra), delay_ms: 0 }],
                    layers: Vec::new(),
                    raw_psd_bytes: None,
        hdr_preview_rgb: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: None,
                    extra_notes: Vec::new(),
                    decode_notice: None,
                });
            }
        }
        return Err(format!(
            "KTX1 GPU compressed texture ({}x{}, GL internal 0x{:X})",
            w, h, gl_internal
        ));
    }
    if bytes.len() >= 48 && &bytes[0..7] == b"\xABKTX 20" {
        let vk_format = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        let w = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        let h = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]).max(1);
        return Err(format!(
            "KTX2 texture ({}x{}, VkFormat {}) — supercompressed GPU block decoding planned for GPU shader pass",
            w, h, vk_format
        ));
    }
    Err("Unrecognized KTX header".into())
}

/// Extract the highest-resolution embedded JPEG preview from Camera RAW files
/// (CR2, CR3, NEF, ARW, DNG, ORF, RW2, RAF, PEF, SRW, 3FR).
fn decode_camera_raw(bytes: &[u8]) -> Result<LoadedImage, String> {
    if let Some(jpeg) = extract_largest_jpeg(bytes) {
        if let Ok(dyn_img) = image::load_from_memory(&jpeg) {
            let notes = vec![
                ("RAW PIPELINE".into(), "EMBEDDED FULL-RES PREVIEW".into()),
                ("PREVIEW STREAM".into(), format!("{} KB JPEG", jpeg.len() / 1024)),
            ];
            return Ok(loaded_from_dynamic(
                dyn_img,
                ImageKind::CameraRaw,
                Some("Camera RAW: displaying embedded high-res JPEG preview".into()),
                notes,
            ));
        }
    }
    // Some DNG files are directly valid TIFFs
    if let Ok(dyn_img) = image::load_from_memory(bytes) {
        return Ok(loaded_from_dynamic(
            dyn_img,
            ImageKind::CameraRaw,
            Some("Decoded directly via TIFF/DNG reader".into()),
            Vec::new(),
        ));
    }
    Err("No embedded JPEG preview found in this RAW file".into())
}

fn decode_fallback_or_preview(bytes: &[u8], kind: ImageKind) -> Result<LoadedImage, String> {
    if let Ok(dyn_img) = image::load_from_memory(bytes) {
        return Ok(loaded_from_dynamic(dyn_img, kind, None, Vec::new()));
    }
    if let Some(jpeg) = extract_largest_jpeg(bytes) {
        if let Ok(dyn_img) = image::load_from_memory(&jpeg) {
            return Ok(loaded_from_dynamic(
                dyn_img,
                kind,
                Some(format!(
                    "{}: rendered embedded JPEG preview",
                    kind.display_name()
                )),
                Vec::new(),
            ));
        }
    }
    Err(format!(
        "{} requires a codec not yet enabled in this zero-C pure-Rust build (no embedded preview found)",
        kind.display_name()
    ))
}

/// Scan a binary container (Camera RAW, PSB, HEIF, etc.) for the largest valid JPEG stream (`FFD8`..`FFD9`).
fn extract_largest_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut best: Option<&[u8]> = None;
    let mut i = 0usize;
    let len = bytes.len();

    while i + 4 < len {
        if bytes[i] == 0xFF && bytes[i + 1] == 0xD8 && bytes[i + 2] == 0xFF {
            // Find matching EOI (0xFF 0xD9) after skipping at least 4 KB for real previews
            let mut j = i + 3;
            let mut found_end = None;
            while j + 1 < len {
                if bytes[j] == 0xFF && bytes[j + 1] == 0xD9 {
                    found_end = Some(j + 2);
                    // Keep scanning only if tiny thumbnail; otherwise accept this EOI
                    if j + 2 - i > 2048 {
                        break;
                    }
                }
                j += 1;
            }
            if let Some(end) = found_end {
                let slice = &bytes[i..end];
                if slice.len() > 2048 && best.map_or(true, |b| slice.len() > b.len()) {
                    best = Some(slice);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    best.map(|s| s.to_vec())
}

/// Tone-map linear HDR float RGB data into RGBA8 using Exposure EV, Gamma, ToneMapMode, and ChannelView.
fn build_hdr_preview(hdr: &[[f32; 3]], w: u32, h: u32, max_dim: u32) -> Option<(u32, u32, Vec<[f32; 3]>)> {
    if w <= max_dim && h <= max_dim {
        return None;
    }
    let scale = (max_dim as f32) / (w.max(h) as f32);
    let pw = ((w as f32 * scale).round() as u32).max(1);
    let ph = ((h as f32 * scale).round() as u32).max(1);
    let mut prev = Vec::with_capacity((pw * ph) as usize);
    let sw = w as usize;
    let sh = h as usize;
    for y in 0..ph as usize {
        let sy = (y * sh / ph as usize).min(sh - 1);
        for x in 0..pw as usize {
            let sx = (x * sw / pw as usize).min(sw - 1);
            prev.push(hdr[sy * sw + sx]);
        }
    }
    Some((pw, ph, prev))
}

/// Blazing-fast LUT-accelerated HDR tonemapper (zero per-pixel powf calls -> 120–240fps live sliders).
pub fn tonemap_hdr_rgba(
    hdr: &[[f32; 3]],
    exposure_ev: f32,
    gamma: f32,
    mode: ToneMapMode,
    channel: ChannelView,
) -> Vec<u8> {
    let gain = 2.0f32.powf(exposure_ev);
    let inv_gamma = 1.0 / gamma.max(0.1);

    // Precompute 4096-entry gamma LUT once per frame (<0.02ms)
    let mut lut = [0u8; 4096];
    for (i, slot) in lut.iter_mut().enumerate() {
        let x = i as f32 / 4095.0;
        *slot = (x.powf(inv_gamma) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    }

    let mut out = vec![255u8; hdr.len() * 4];
    for (&[r0, g0, b0], dst) in hdr.iter().zip(out.chunks_exact_mut(4)) {
        let r = apply_tonemap(r0 * gain, mode);
        let g = apply_tonemap(g0 * gain, mode);
        let b = apply_tonemap(b0 * gain, mode);

        let ri = lut[((r * 4095.0) as usize).min(4095)];
        let gi = lut[((g * 4095.0) as usize).min(4095)];
        let bi = lut[((b * 4095.0) as usize).min(4095)];

        match channel {
            ChannelView::Rgb => {
                dst[0] = ri;
                dst[1] = gi;
                dst[2] = bi;
            }
            ChannelView::Red => {
                dst[0] = ri;
                dst[1] = ri;
                dst[2] = ri;
            }
            ChannelView::Green => {
                dst[0] = gi;
                dst[1] = gi;
                dst[2] = gi;
            }
            ChannelView::Blue => {
                dst[0] = bi;
                dst[1] = bi;
                dst[2] = bi;
            }
            ChannelView::Luma => {
                let l = (0.2126 * ri as f32 + 0.7152 * gi as f32 + 0.0722 * bi as f32) as u8;
                dst[0] = l;
                dst[1] = l;
                dst[2] = l;
            }
        }
    }
    out
}

#[inline]
fn apply_tonemap(x: f32, mode: ToneMapMode) -> f32 {
    let x = x.max(0.0);
    match mode {
        ToneMapMode::Aces => {
            // Narkowicz ACES filmic approximation
            let a = 2.51;
            let b = 0.03;
            let c = 2.43;
            let d = 0.59;
            let e = 0.14;
            ((x * (a * x + b)) / (x * (c * x + d) + e)).clamp(0.0, 1.0)
        }
        ToneMapMode::Reinhard => x / (1.0 + x),
        ToneMapMode::Linear => x.clamp(0.0, 1.0),
    }
}

/// Real-time 3D Equirectangular Environment Sphere Renderer for EXR, HDR, and 360° images.
#[allow(clippy::too_many_arguments)]
pub fn render_3d_equirectangular(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    out_w: usize,
    out_h: usize,
    yaw_rad: f32,
    pitch_rad: f32,
    fov_deg: f32,
) -> Vec<u8> {
    let sw = src_w.max(1) as usize;
    let sh = src_h.max(1) as usize;
    let mut out = vec![0u8; out_w * out_h * 4];
    if src_rgba.len() < sw * sh * 4 {
        return out;
    }

    let aspect = out_w as f32 / out_h.max(1) as f32;
    let half_tan = (fov_deg.to_radians() * 0.5).tan();

    let cy = yaw_rad.cos();
    let sy = yaw_rad.sin();
    let cp = pitch_rad.cos();
    let sp = pitch_rad.sin();

    // Camera basis vectors: forward, right, up
    let fwd = [sy * cp, sp, cy * cp];
    let right = [cy, 0.0, -sy];
    let up = [-sy * sp, cp, -cy * sp];

    let inv_two_pi = 1.0 / std::f32::consts::TAU;
    let inv_pi = 1.0 / std::f32::consts::PI;

    for y in 0..out_h {
        let ndc_y = (1.0 - 2.0 * (y as f32 + 0.5) / out_h as f32) * half_tan;
        for x in 0..out_w {
            let ndc_x = (2.0 * (x as f32 + 0.5) / out_w as f32 - 1.0) * aspect * half_tan;

            let dx = fwd[0] + right[0] * ndc_x + up[0] * ndc_y;
            let dy = fwd[1] + right[1] * ndc_x + up[1] * ndc_y;
            let dz = fwd[2] + right[2] * ndc_x + up[2] * ndc_y;

            let inv_len = 1.0 / (dx * dx + dy * dy + dz * dz).sqrt().max(1e-6);
            let vx = dx * inv_len;
            let vy = (dy * inv_len).clamp(-1.0, 1.0);
            let vz = dz * inv_len;

            let u = 0.5 + vz.atan2(vx) * inv_two_pi;
            let v = 0.5 - vy.asin() * inv_pi;

            let sx = ((u.rem_euclid(1.0) * (sw as f32)) as usize).min(sw - 1);
            let sy_idx = ((v.clamp(0.0, 1.0) * (sh as f32)) as usize).min(sh - 1);

            let si = (sy_idx * sw + sx) * 4;
            let di = (y * out_w + x) * 4;
            out[di] = src_rgba[si];
            out[di + 1] = src_rgba[si + 1];
            out[di + 2] = src_rgba[si + 2];
            out[di + 3] = 255;
        }
    }

    out
}

/// Re-save / export an RGBA8 image buffer to disk in PNG, JPEG, WebP, BMP, TIFF, TGA, ICO, or QOI.
pub fn save_image_to_path(
    rgba: &[u8],
    width: u32,
    height: u32,
    dest: &Path,
) -> Result<(), String> {
    let img_buf = RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| "Image buffer dimensions mismatch".to_string())?;
    let dyn_img = DynamicImage::ImageRgba8(img_buf);

    let ext = dest
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "png".to_string());

    match ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => dyn_img
            .to_rgb8()
            .save_with_format(dest, ImageFormat::Jpeg)
            .map_err(|e| format!("Failed to save JPEG: {}", e)),
        "bmp" => dyn_img
            .to_rgb8()
            .save_with_format(dest, ImageFormat::Bmp)
            .map_err(|e| format!("Failed to save BMP: {}", e)),
        "webp" => dyn_img
            .save_with_format(dest, ImageFormat::WebP)
            .map_err(|e| format!("Failed to save WebP: {}", e)),
        "tif" | "tiff" => dyn_img
            .save_with_format(dest, ImageFormat::Tiff)
            .map_err(|e| format!("Failed to save TIFF: {}", e)),
        "tga" => dyn_img
            .save_with_format(dest, ImageFormat::Tga)
            .map_err(|e| format!("Failed to save TGA: {}", e)),
        "ico" => {
            let resized = if width > 256 || height > 256 {
                dyn_img.resize(256, 256, image::imageops::FilterType::Lanczos3)
            } else {
                dyn_img
            };
            resized
                .save_with_format(dest, ImageFormat::Ico)
                .map_err(|e| format!("Failed to save ICO: {}", e))
        }
        "qoi" => dyn_img
            .save_with_format(dest, ImageFormat::Qoi)
            .map_err(|e| format!("Failed to save QOI: {}", e)),
        _ => dyn_img
            .save_with_format(dest, ImageFormat::Png)
            .map_err(|e| format!("Failed to save PNG: {}", e)),
    }
}

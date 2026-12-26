use crate::detector::ImageKind;
use crate::viewers::image_decode::{ImageFrame, ImageLayer, LoadedImage};
use flate2::read::DeflateDecoder;
use resvg::tiny_skia;
use std::collections::HashMap;
use std::io::{Cursor, Read};

#[derive(Debug, Clone)]
pub struct FigmaLayerNode {
    pub id: (u32, u32),
    pub name: String,
    pub node_type: String,
    pub visible: bool,
    pub opacity: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub corner_radius: f32,
    pub fill_rgba: Option<[u8; 4]>,
    pub stroke_rgba: Option<[u8; 4]>,
    pub stroke_weight: f32,
    pub image_hash: Option<String>,
    pub children: Vec<FigmaLayerNode>,
}

#[derive(Debug, Clone)]
pub struct FigmaPage {
    pub name: String,
    pub bg_color: [u8; 4],
    pub layers: Vec<FigmaLayerNode>,
}

#[derive(Debug, Clone)]
pub struct FigmaDocument {
    pub project_name: String,
    pub pages: Vec<FigmaPage>,
    pub active_page: usize,
    pub embedded_images: HashMap<String, (u32, u32, Vec<u8>)>,
    pub thumbnail_fallback: Option<(u32, u32, Vec<u8>)>,
}

impl FigmaDocument {
    /// Build `Vec<ImageLayer>` for the active page so the right sidebar displays toggleable layers like PSD.
    pub fn build_ui_layers(&self) -> Vec<ImageLayer> {
        let Some(page) = self.pages.get(self.active_page) else {
            return Vec::new();
        };
        page.layers
            .iter()
            .map(|l| ImageLayer {
                name: format!("{} [{}]", l.name, l.node_type),
                visible: l.visible,
                opacity: l.opacity,
                offset_x: l.x.round() as i32,
                offset_y: l.y.round() as i32,
                width: l.w.max(1.0).round() as u32,
                height: l.h.max(1.0).round() as u32,
                rgba: None,
                psd_index: None,
                toggleable: true,
            })
            .collect()
    }

    /// Sync layer visibility toggles from the UI back into the active page's layers and re-render crisply.
    pub fn render_active_page_with_visibility(
        &mut self,
        ui_layers: &[ImageLayer],
    ) -> (u32, u32, Vec<u8>) {
        if let Some(page) = self.pages.get_mut(self.active_page) {
            for (i, ui_l) in ui_layers.iter().enumerate() {
                if let Some(node) = page.layers.get_mut(i) {
                    node.visible = ui_l.visible;
                }
            }
        }
        self.render_active_page()
    }

    /// Render the currently active Figma page at high resolution (up to 2200px) using `tiny_skia`.
    pub fn render_active_page(&self) -> (u32, u32, Vec<u8>) {
        let Some(page) = self.pages.get(self.active_page) else {
            if let Some((w, h, ref px)) = self.thumbnail_fallback {
                return (w, h, px.clone());
            }
            return (800, 600, vec![0x18; 800 * 600 * 4]);
        };

        // If this page is a single embedded image asset layer (fallback mode), render it at full native res!
        if page.layers.len() == 1 {
            if let Some(ref hash) = page.layers[0].image_hash {
                if !page.layers[0].visible {
                    return (800, 600, vec![0u8; 800 * 600 * 4]);
                }
                if let Some((w, h, ref px)) = self.embedded_images.get(hash) {
                    return (*w, *h, px.clone());
                }
            }
        }

        // Compute bounding box of all layers on this page
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for l in &page.layers {
            if l.w > 0.5 && l.h > 0.5 {
                min_x = min_x.min(l.x);
                min_y = min_y.min(l.y);
                max_x = max_x.max(l.x + l.w);
                max_y = max_y.max(l.y + l.h);
            }
        }

        if !min_x.is_finite() || (max_x - min_x) < 2.0 || (max_y - min_y) < 2.0 {
            if let Some((w, h, ref px)) = self.thumbnail_fallback {
                return (w, h, px.clone());
            }
            return (1024, 768, vec![0x1E; 1024 * 768 * 4]);
        }

        let pad = ((max_x - min_x).max(max_y - min_y) * 0.04).clamp(16.0, 96.0);
        let vb_x = min_x - pad;
        let vb_y = min_y - pad;
        let vb_w = (max_x - min_x) + pad * 2.0;
        let vb_h = (max_y - min_y) + pad * 2.0;

        let target_max = 2200.0f32;
        let scale = (target_max / vb_w.max(vb_h)).clamp(0.15, 4.0);
        let out_w = ((vb_w * scale).ceil() as u32).clamp(64, 2400);
        let out_h = ((vb_h * scale).ceil() as u32).clamp(64, 2400);

        let Some(mut pixmap) = tiny_skia::Pixmap::new(out_w, out_h) else {
            return (64, 64, vec![0x1E; 64 * 64 * 4]);
        };

        let bg = page.bg_color;
        pixmap.fill(tiny_skia::Color::from_rgba8(bg[0], bg[1], bg[2], bg[3]));

        let base_tx = tiny_skia::Transform::from_scale(scale, scale)
            .pre_translate(-vb_x, -vb_y);

        for layer in &page.layers {
            render_node_recursive(
                &mut pixmap,
                layer,
                base_tx,
                1.0,
                &self.embedded_images,
            );
        }

        let rgba = unpremultiply(pixmap.data());
        (out_w, out_h, rgba)
    }
}

fn render_node_recursive(
    pixmap: &mut tiny_skia::Pixmap,
    node: &FigmaLayerNode,
    parent_tx: tiny_skia::Transform,
    parent_alpha: f32,
    images: &HashMap<String, (u32, u32, Vec<u8>)>,
) {
    if !node.visible || node.opacity <= 0.005 {
        return;
    }
    let alpha = (parent_alpha * node.opacity).clamp(0.0, 1.0);
    let node_tx = parent_tx.pre_translate(node.x, node.y);

    if node.w > 0.5 && node.h > 0.5 {
        // 1. Fill
        if let Some(fill) = node.fill_rgba {
            let a = ((fill[3] as f32) * alpha).clamp(0.0, 255.0) as u8;
            if a > 0 {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(fill[0], fill[1], fill[2], a);
                paint.anti_alias = true;
                if let Some(path) = build_node_shape(node) {
                    pixmap.fill_path(
                        &path,
                        &paint,
                        tiny_skia::FillRule::Winding,
                        node_tx,
                        None,
                    );
                }
            }
        }

        // 2. Embedded image fill (if node references an image hash)
        if let Some(ref hash) = node.image_hash {
            if let Some((iw, ih, ref px)) = images.get(hash) {
                if let Some(mut img_pm) = tiny_skia::Pixmap::new(*iw, *ih) {
                    // Premultiply into img_pm
                    let dst = img_pm.data_mut();
                    for (s, d) in px.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                        let fa = (s[3] as f32 / 255.0) * alpha;
                        d[0] = (s[0] as f32 * fa).round() as u8;
                        d[1] = (s[1] as f32 * fa).round() as u8;
                        d[2] = (s[2] as f32 * fa).round() as u8;
                        d[3] = (fa * 255.0).round() as u8;
                    }
                    let sx = node.w / (*iw as f32).max(1.0);
                    let sy = node.h / (*ih as f32).max(1.0);
                    let img_tx = node_tx.pre_scale(sx, sy);
                    let pp = tiny_skia::PixmapPaint {
                        opacity: 1.0,
                        blend_mode: tiny_skia::BlendMode::SourceOver,
                        quality: tiny_skia::FilterQuality::Bilinear,
                    };
                    pixmap.draw_pixmap(0, 0, img_pm.as_ref(), &pp, img_tx, None);
                }
            }
        }

        // 3. Stroke
        if let Some(stroke_col) = node.stroke_rgba {
            let a = ((stroke_col[3] as f32) * alpha).clamp(0.0, 255.0) as u8;
            if a > 0 && node.stroke_weight > 0.05 {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(stroke_col[0], stroke_col[1], stroke_col[2], a);
                paint.anti_alias = true;
                let mut stroke = tiny_skia::Stroke::default();
                stroke.width = node.stroke_weight;
                if let Some(path) = build_node_shape(node) {
                    pixmap.stroke_path(&path, &paint, &stroke, node_tx, None);
                }
            }
        }
    }

    for child in &node.children {
        render_node_recursive(pixmap, child, node_tx, alpha, images);
    }
}

fn build_node_shape(node: &FigmaLayerNode) -> Option<tiny_skia::Path> {
    let w = node.w.max(0.5);
    let h = node.h.max(0.5);
    if node.node_type == "ELLIPSE" {
        let rect = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h)?;
        return tiny_skia::PathBuilder::from_oval(rect);
    }
    if node.node_type == "LINE" {
        let mut pb = tiny_skia::PathBuilder::new();
        pb.move_to(0.0, 0.0);
        pb.line_to(w, 0.0);
        return pb.finish();
    }
    let r = node.corner_radius.min(w * 0.5).min(h * 0.5);
    if r > 0.5 {
        let mut pb = tiny_skia::PathBuilder::new();
        let k = r * 0.55228475;
        pb.move_to(r, 0.0);
        pb.line_to(w - r, 0.0);
        pb.cubic_to(w - r + k, 0.0, w, r - k, w, r);
        pb.line_to(w, h - r);
        pb.cubic_to(w, h - r + k, w - r + k, h, w - r, h);
        pb.line_to(r, h);
        pb.cubic_to(r - k, h, 0.0, h - r + k, 0.0, h - r);
        pb.line_to(0.0, r);
        pb.cubic_to(0.0, r - k, r - k, 0.0, r, 0.0);
        pb.close();
        pb.finish()
    } else {
        let rect = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h)?;
        Some(tiny_skia::PathBuilder::from_rect(rect))
    }
}

/// Decode a Figma `.fig` ZIP container into a high-resolution `LoadedImage` with Pages & Layers.
pub fn decode_figma_zip(bytes: &[u8]) -> Result<LoadedImage, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Figma ZIP error: {}", e))?;

    let mut project_name = String::from("FIGMA PROJECT");
    let mut canvas_bytes: Option<Vec<u8>> = None;
    let mut thumbnail: Option<(u32, u32, Vec<u8>)> = None;
    let mut embedded_images: HashMap<String, (u32, u32, Vec<u8>)> = HashMap::new();

    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let name = entry.name().to_string();
        if entry.is_dir() {
            continue;
        }
        let mut buf = Vec::new();
        if entry.read_to_end(&mut buf).is_err() {
            continue;
        }
        if name == "meta.json" {
            if let Ok(text) = std::str::from_utf8(&buf) {
                if let Some(title) = extract_json_string(text, "file_name") {
                    project_name = title;
                }
            }
        } else if name == "canvas.fig" {
            canvas_bytes = Some(buf);
        } else if name == "thumbnail.png" {
            if let Ok(img) = image::load_from_memory(&buf) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                thumbnail = Some((w, h, rgba.into_raw()));
            }
        } else if name.starts_with("images/") && !buf.is_empty() {
            let key = name.trim_start_matches("images/").to_string();
            if let Ok(img) = image::load_from_memory(&buf) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                embedded_images.insert(key, (w, h, rgba.into_raw()));
            }
        }
    }

    // Attempt full Kiwi binary parse of `canvas.fig` for Projects -> Pages -> Layers
    let mut pages: Vec<FigmaPage> = Vec::new();
    let mut kiwi_note: Option<String> = None;

    if let Some(ref cbytes) = canvas_bytes {
        match parse_fig_kiwi_pages(cbytes) {
            Ok((doc_title, parsed_pages)) if !parsed_pages.is_empty() => {
                if !doc_title.is_empty() {
                    project_name = doc_title;
                }
                pages = parsed_pages;
            }
            Ok(_) => {
                kiwi_note = Some("canvas.fig parsed with 0 vector pages; showing embedded assets".into());
            }
            Err(e) => {
                kiwi_note = Some(e);
            }
        }
    }

    // Fallback: if canvas.fig uses zstd or had no decodable pages, expose all embedded high-res images + thumbnail as toggleable pages/layers!
    if pages.is_empty() {
        let mut asset_layers = Vec::new();
        let mut keys: Vec<String> = embedded_images.keys().cloned().collect();
        keys.sort();
        let mut cursor_x = 0.0f32;
        for (idx, k) in keys.iter().enumerate() {
            if let Some((iw, ih, _)) = embedded_images.get(k) {
                asset_layers.push(FigmaLayerNode {
                    id: (1, idx as u32 + 1),
                    name: format!("ASSET {}", &k[..k.len().min(10)]),
                    node_type: "IMAGE".into(),
                    visible: idx == 0,
                    opacity: 1.0,
                    x: cursor_x,
                    y: 0.0,
                    w: *iw as f32,
                    h: *ih as f32,
                    corner_radius: 0.0,
                    fill_rgba: None,
                    stroke_rgba: None,
                    stroke_weight: 0.0,
                    image_hash: Some(k.clone()),
                    children: Vec::new(),
                });
                cursor_x += (*iw as f32) + 40.0;
            }
        }

        if !asset_layers.is_empty() {
            // Create a dedicated page per high-res embedded asset PLUS a combined overview page
            pages.push(FigmaPage {
                name: format!("EMBEDDED ASSETS ({})", asset_layers.len()),
                bg_color: [0x14, 0x14, 0x16, 0xFF],
                layers: asset_layers,
            });
            for (idx, k) in keys.iter().take(12).enumerate() {
                if let Some((iw, ih, _)) = embedded_images.get(k) {
                    pages.push(FigmaPage {
                        name: format!("ASSET {:02} ({}×{})", idx + 1, iw, ih),
                        bg_color: [0x14, 0x14, 0x16, 0xFF],
                        layers: vec![FigmaLayerNode {
                            id: (2, idx as u32 + 1),
                            name: format!("IMAGE {}", &k[..k.len().min(12)]),
                            node_type: "IMAGE".into(),
                            visible: true,
                            opacity: 1.0,
                            x: 0.0,
                            y: 0.0,
                            w: *iw as f32,
                            h: *ih as f32,
                            corner_radius: 0.0,
                            fill_rgba: None,
                            stroke_rgba: None,
                            stroke_weight: 0.0,
                            image_hash: Some(k.clone()),
                            children: Vec::new(),
                        }],
                    });
                }
            }
        } else if let Some((tw, th, _)) = thumbnail {
            pages.push(FigmaPage {
                name: "PREVIEW".into(),
                bg_color: [0x14, 0x14, 0x16, 0xFF],
                layers: vec![FigmaLayerNode {
                    id: (1, 1),
                    name: "THUMBNAIL".into(),
                    node_type: "PREVIEW".into(),
                    visible: true,
                    opacity: 1.0,
                    x: 0.0,
                    y: 0.0,
                    w: tw as f32,
                    h: th as f32,
                    corner_radius: 0.0,
                    fill_rgba: None,
                    stroke_rgba: None,
                    stroke_weight: 0.0,
                    image_hash: None,
                    children: Vec::new(),
                }],
            });
        }
    }

    let figma_doc = FigmaDocument {
        project_name: project_name.clone(),
        pages,
        active_page: 0,
        embedded_images,
        thumbnail_fallback: thumbnail,
    };

    let (w, h, rgba) = figma_doc.render_active_page();
    let ui_layers = figma_doc.build_ui_layers();
    let page_count = figma_doc.pages.len();
    let img_count = figma_doc.embedded_images.len();

    let mut extra_notes = vec![
        ("PROJECT".into(), project_name),
        ("PAGES".into(), format!("{}", page_count)),
        ("EMBEDDED IMAGES".into(), format!("{}", img_count)),
    ];
    if let Some(ref note) = kiwi_note {
        extra_notes.push(("PARSER NOTE".into(), note.clone()));
    }

    Ok(LoadedImage {
        kind: ImageKind::Fig,
        width: w,
        height: h,
        color_info: format!("FIGMA ({} PAGES)", page_count),
        bit_depth: "VECTOR + ASSETS".into(),
        has_alpha: true,
        hdr_rgb: None,
        hdr_preview_rgb: None,
        frames: vec![ImageFrame { rgba, delay_ms: 0 }],
        layers: ui_layers,
        raw_psd_bytes: None,
        svg_tree: None,
        svg_viewbox: None,
        figma_doc: Some(figma_doc),
        extra_notes,
        decode_notice: kiwi_note,
    })
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let pat = format!("\"{}\"", key);
    let idx = json.find(&pat)?;
    let rest = &json[idx + pat.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    if !after.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut esc = false;
    for ch in after[1..].chars() {
        if esc {
            out.push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

// =========================================================================
// Pure-Rust Figma `fig-kiwi` Binary Schema + Message Decoder
// =========================================================================

#[derive(Debug, Clone)]
struct KiwiField {
    name: String,
    type_id: i32,
    is_array: bool,
    value: u32,
}

#[derive(Debug, Clone)]
struct KiwiDef {
    name: String,
    kind: u8, // 0 = ENUM, 1 = STRUCT, 2 = MESSAGE
    fields: Vec<KiwiField>,
}

#[derive(Debug, Clone)]
enum KiwiVal {
    Bool(bool),
    Int(i64),
    Uint(u64),
    Float(f32),
    Str(String),
    Bytes(Vec<u8>),
    Enum(String),
    Obj(HashMap<String, KiwiVal>),
    Arr(Vec<KiwiVal>),
}

impl KiwiVal {
    fn as_obj(&self) -> Option<&HashMap<String, KiwiVal>> {
        if let Self::Obj(m) = self { Some(m) } else { None }
    }
    fn as_arr(&self) -> Option<&[KiwiVal]> {
        if let Self::Arr(v) = self { Some(v) } else { None }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) | Self::Enum(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn as_f32(&self) -> Option<f32> {
        match self {
            Self::Float(f) => Some(*f),
            Self::Int(i) => Some(*i as f32),
            Self::Uint(u) => Some(*u as f32),
            _ => None,
        }
    }
    fn as_u32(&self) -> Option<u32> {
        match self {
            Self::Uint(u) => Some(*u as u32),
            Self::Int(i) => Some(*i as u32),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        if let Self::Bool(b) = self { Some(*b) } else { None }
    }
}

struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn read_u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.data.len() {
            return Err("Unexpected EOF".into());
        }
        let b = self.data[self.pos];
        self.pos += 1;
        Ok(b)
    }
    fn read_varuint(&mut self) -> Result<u64, String> {
        let mut val = 0u64;
        let mut shift = 0u32;
        loop {
            let b = self.read_u8()?;
            val |= ((b & 0x7F) as u64) << shift;
            if (b & 0x80) == 0 {
                return Ok(val);
            }
            shift += 7;
            if shift > 63 {
                return Err("Varuint overflow".into());
            }
        }
    }
    fn read_varint(&mut self) -> Result<i64, String> {
        let v = self.read_varuint()?;
        Ok(((v >> 1) as i64) ^ (-((v & 1) as i64)))
    }
    fn read_varfloat(&mut self) -> Result<f32, String> {
        let first = self.read_u8()?;
        if first == 0 {
            return Ok(0.0);
        }
        let b1 = self.read_u8()?;
        let b2 = self.read_u8()?;
        let b3 = self.read_u8()?;
        let mut bits = (first as u32) | ((b1 as u32) << 8) | ((b2 as u32) << 16) | ((b3 as u32) << 24);
        bits = (bits << 23) | (bits >> 9);
        Ok(f32::from_bits(bits))
    }
    fn read_string(&mut self) -> Result<String, String> {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.data.len() {
            return Err("Unterminated Kiwi string".into());
        }
        let s = String::from_utf8_lossy(&self.data[start..self.pos]).to_string();
        self.pos += 1;
        Ok(s)
    }
    fn read_bytes(&mut self) -> Result<Vec<u8>, String> {
        let len = self.read_varuint()? as usize;
        if self.pos + len > self.data.len() {
            return Err("Byte array out of bounds".into());
        }
        let out = self.data[self.pos..self.pos + len].to_vec();
        self.pos += len;
        Ok(out)
    }
}

fn inflate_chunk(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        return Err("Figma canvas uses Zstd compression; showing embedded assets".into());
    }
    let mut out = Vec::new();
    let mut dec = DeflateDecoder::new(raw);
    if dec.read_to_end(&mut out).is_ok() && !out.is_empty() {
        return Ok(out);
    }
    // Fallback: try zlib wrapper
    out.clear();
    let mut zdec = flate2::read::ZlibDecoder::new(raw);
    zdec.read_to_end(&mut out)
        .map_err(|e| format!("Figma chunk inflate failed: {}", e))?;
    Ok(out)
}

fn decode_kiwi_schema(bytes: &[u8]) -> Result<Vec<KiwiDef>, String> {
    let mut r = ByteReader::new(bytes);
    let def_count = r.read_varuint()? as usize;
    if def_count > 4096 {
        return Err("Invalid Kiwi schema definition count".into());
    }
    let mut defs = Vec::with_capacity(def_count);
    for _ in 0..def_count {
        let name = r.read_string()?;
        let kind = r.read_u8()?;
        let field_count = r.read_varuint()? as usize;
        let mut fields = Vec::with_capacity(field_count);
        for _ in 0..field_count {
            let fname = r.read_string()?;
            let type_id = r.read_varint()? as i32;
            let is_array = r.read_u8()? != 0;
            let value = r.read_varuint()? as u32;
            fields.push(KiwiField {
                name: fname,
                type_id,
                is_array,
                value,
            });
        }
        defs.push(KiwiDef { name, kind, fields });
    }
    Ok(defs)
}

fn decode_kiwi_type(
    r: &mut ByteReader<'_>,
    defs: &[KiwiDef],
    type_id: i32,
    depth: usize,
) -> Result<KiwiVal, String> {
    if depth > 48 {
        return Err("Kiwi recursion limit".into());
    }
    match type_id {
        -1 => Ok(KiwiVal::Bool(r.read_u8()? != 0)),
        -2 => Ok(KiwiVal::Uint(r.read_u8()? as u64)),
        -3 => Ok(KiwiVal::Int(r.read_varint()?)),
        -4 => Ok(KiwiVal::Uint(r.read_varuint()?)),
        -5 => Ok(KiwiVal::Float(r.read_varfloat()?)),
        -6 => Ok(KiwiVal::Str(r.read_string()?)),
        -7 => Ok(KiwiVal::Bytes(r.read_bytes()?)),
        -8 => Ok(KiwiVal::Int(r.read_varint()?)),
        -9 => Ok(KiwiVal::Uint(r.read_varuint()?)),
        id if id >= 0 && (id as usize) < defs.len() => {
            let def = &defs[id as usize];
            match def.kind {
                0 => {
                    // ENUM
                    let v = r.read_varuint()? as u32;
                    let name = def
                        .fields
                        .iter()
                        .find(|f| f.value == v)
                        .map(|f| f.name.clone())
                        .unwrap_or_else(|| format!("{}", v));
                    Ok(KiwiVal::Enum(name))
                }
                1 => {
                    // STRUCT
                    let mut map = HashMap::new();
                    for f in &def.fields {
                        let val = decode_kiwi_field(r, defs, f, depth + 1)?;
                        map.insert(f.name.clone(), val);
                    }
                    Ok(KiwiVal::Obj(map))
                }
                2 => {
                    // MESSAGE
                    let mut map = HashMap::new();
                    loop {
                        let fid = r.read_varuint()? as u32;
                        if fid == 0 {
                            break;
                        }
                        let Some(f) = def.fields.iter().find(|f| f.value == fid) else {
                            return Err(format!("Unknown Kiwi field {} in {}", fid, def.name));
                        };
                        let val = decode_kiwi_field(r, defs, f, depth + 1)?;
                        map.insert(f.name.clone(), val);
                    }
                    Ok(KiwiVal::Obj(map))
                }
                _ => Err("Unknown Kiwi def kind".into()),
            }
        }
        _ => Err(format!("Unknown Kiwi type_id {}", type_id)),
    }
}

fn decode_kiwi_field(
    r: &mut ByteReader<'_>,
    defs: &[KiwiDef],
    f: &KiwiField,
    depth: usize,
) -> Result<KiwiVal, String> {
    if f.is_array {
        let len = r.read_varuint()? as usize;
        if len > 200_000 {
            return Err("Kiwi array too large".into());
        }
        let mut items = Vec::with_capacity(len.min(1024));
        for _ in 0..len {
            items.push(decode_kiwi_type(r, defs, f.type_id, depth + 1)?);
        }
        Ok(KiwiVal::Arr(items))
    } else {
        decode_kiwi_type(r, defs, f.type_id, depth + 1)
    }
}

fn parse_fig_kiwi_pages(canvas: &[u8]) -> Result<(String, Vec<FigmaPage>), String> {
    if canvas.len() < 16 || (!canvas.starts_with(b"fig-kiwi") && !canvas.starts_with(b"fig-jam.")) {
        return Err("Not a fig-kiwi canvas binary".into());
    }
    let mut pos = 12usize; // 8-byte magic + 4-byte version
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    while pos + 4 <= canvas.len() && chunks.len() < 2 {
        let clen = u32::from_le_bytes([
            canvas[pos],
            canvas[pos + 1],
            canvas[pos + 2],
            canvas[pos + 3],
        ]) as usize;
        pos += 4;
        if pos + clen > canvas.len() {
            break;
        }
        chunks.push(inflate_chunk(&canvas[pos..pos + clen])?);
        pos += clen;
    }
    if chunks.len() < 2 {
        return Err("Figma canvas.fig missing schema/data chunks".into());
    }

    let defs = decode_kiwi_schema(&chunks[0])?;
    let msg_idx = defs
        .iter()
        .position(|d| d.name == "Message")
        .ok_or_else(|| "Kiwi schema missing Message root".to_string())?;

    let mut r = ByteReader::new(&chunks[1]);
    let root = decode_kiwi_type(&mut r, &defs, msg_idx as i32, 0)?;
    let root_obj = root.as_obj().ok_or_else(|| "Root not an object".to_string())?;
    let node_changes = root_obj
        .get("nodeChanges")
        .and_then(|v| v.as_arr())
        .ok_or_else(|| "Missing nodeChanges in Figma document".to_string())?;

    // Collect all nodes keyed by GUID (sessionID, localID)
    let mut raw_nodes: HashMap<(u32, u32), FigmaLayerNode> = HashMap::new();
    let mut parent_map: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    let mut order_list: Vec<(u32, u32)> = Vec::new();
    let mut doc_title = String::new();

    for nc in node_changes {
        let Some(obj) = nc.as_obj() else { continue };
        let Some(guid) = obj.get("guid").and_then(extract_guid) else { continue };
        let node_type = obj
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("FRAME")
            .to_string();
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&node_type)
            .to_string();
        if node_type == "DOCUMENT" && !name.is_empty() {
            doc_title = name.clone();
        }
        let visible = obj.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
        let opacity = obj.get("opacity").and_then(|v| v.as_f32()).unwrap_or(1.0);
        let (w, h) = obj
            .get("size")
            .and_then(|v| v.as_obj())
            .map(|sz| {
                (
                    sz.get("x").and_then(|v| v.as_f32()).unwrap_or(0.0),
                    sz.get("y").and_then(|v| v.as_f32()).unwrap_or(0.0),
                )
            })
            .unwrap_or((0.0, 0.0));
        let (x, y) = obj
            .get("transform")
            .and_then(|v| v.as_obj())
            .map(|tf| {
                (
                    tf.get("m02").and_then(|v| v.as_f32()).unwrap_or(0.0),
                    tf.get("m12").and_then(|v| v.as_f32()).unwrap_or(0.0),
                )
            })
            .unwrap_or((0.0, 0.0));
        let corner_radius = obj
            .get("cornerRadius")
            .and_then(|v| v.as_f32())
            .unwrap_or(0.0);
        let stroke_weight = obj
            .get("strokeWeight")
            .and_then(|v| v.as_f32())
            .unwrap_or(1.0);

        let (fill_rgba, image_hash) = extract_paint(obj.get("fillPaints"));
        let (stroke_rgba, _) = extract_paint(obj.get("strokePaints"));

        // Canvas background color
        let bg_override = obj.get("backgroundColor").and_then(extract_color);
        let final_fill = fill_rgba.or(bg_override);

        if let Some(p_guid) = obj
            .get("parentIndex")
            .and_then(|v| v.as_obj())
            .and_then(|pi| pi.get("guid"))
            .and_then(extract_guid)
        {
            parent_map.insert(guid, p_guid);
        }

        order_list.push(guid);
        raw_nodes.insert(
            guid,
            FigmaLayerNode {
                id: guid,
                name,
                node_type,
                visible,
                opacity,
                x,
                y,
                w,
                h,
                corner_radius,
                fill_rgba: final_fill,
                stroke_rgba,
                stroke_weight,
                image_hash,
                children: Vec::new(),
            },
        );
    }

    // Build parent -> children adjacency list preserving order
    let mut children_by_parent: HashMap<(u32, u32), Vec<(u32, u32)>> = HashMap::new();
    for &guid in &order_list {
        if let Some(&p) = parent_map.get(&guid) {
            children_by_parent.entry(p).or_default().push(guid);
        }
    }

    // Build FigmaPage for every CANVAS node
    let mut pages = Vec::new();
    for &guid in &order_list {
        let Some(node) = raw_nodes.get(&guid) else { continue };
        if node.node_type == "CANVAS" {
            let bg = node.fill_rgba.unwrap_or([0x1E, 0x1E, 0x22, 0xFF]);
            let top_kids = children_by_parent
                .get(&guid)
                .cloned()
                .unwrap_or_default();
            let mut layers = Vec::new();
            for kid_id in top_kids {
                if let Some(built) = build_tree_node(kid_id, &raw_nodes, &children_by_parent, 0) {
                    layers.push(built);
                }
            }
            pages.push(FigmaPage {
                name: node.name.clone(),
                bg_color: bg,
                layers,
            });
        }
    }

    Ok((doc_title, pages))
}

fn build_tree_node(
    id: (u32, u32),
    nodes: &HashMap<(u32, u32), FigmaLayerNode>,
    children_map: &HashMap<(u32, u32), Vec<(u32, u32)>>,
    depth: usize,
) -> Option<FigmaLayerNode> {
    if depth > 24 {
        return None;
    }
    let mut node = nodes.get(&id)?.clone();
    if let Some(kids) = children_map.get(&id) {
        for &k in kids {
            if let Some(child) = build_tree_node(k, nodes, children_map, depth + 1) {
                node.children.push(child);
            }
        }
    }
    Some(node)
}

fn extract_guid(v: &KiwiVal) -> Option<(u32, u32)> {
    let m = v.as_obj()?;
    let s = m.get("sessionID")?.as_u32()?;
    let l = m.get("localID")?.as_u32()?;
    Some((s, l))
}

fn extract_color(v: &KiwiVal) -> Option<[u8; 4]> {
    let m = v.as_obj()?;
    let r = (m.get("r")?.as_f32()?.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (m.get("g")?.as_f32()?.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (m.get("b")?.as_f32()?.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (m.get("a").and_then(|x| x.as_f32()).unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    Some([r, g, b, a])
}

fn extract_paint(v: Option<&KiwiVal>) -> (Option<[u8; 4]>, Option<String>) {
    let Some(arr) = v.and_then(|x| x.as_arr()) else {
        return (None, None);
    };
    let mut col: Option<[u8; 4]> = None;
    let mut img_hash: Option<String> = None;
    for item in arr {
        let Some(m) = item.as_obj() else { continue };
        if m.get("visible").and_then(|x| x.as_bool()) == Some(false) {
            continue;
        }
        let op = m.get("opacity").and_then(|x| x.as_f32()).unwrap_or(1.0);
        if col.is_none() {
            if let Some(mut c) = m.get("color").and_then(extract_color) {
                c[3] = ((c[3] as f32) * op).clamp(0.0, 255.0) as u8;
                col = Some(c);
            }
        }
        if img_hash.is_none() {
            if let Some(im) = m.get("image").and_then(|x| x.as_obj()) {
                if let Some(KiwiVal::Bytes(hash_bytes)) = im.get("hash") {
                    let hex: String = hash_bytes.iter().map(|b| format!("{:02x}", b)).collect();
                    if !hex.is_empty() {
                        img_hash = Some(hex);
                    }
                }
            }
        }
    }
    (col, img_hash)
}

fn unpremultiply(data: &[u8]) -> Vec<u8> {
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

use crate::detector::OfficeKind;
use crate::spring::track_tooltip;
use crate::theme::{pill_button, pill_search_bar, Palette, ThemeConfig};
use crate::viewers::office_convert::{OfficeDocCategory, OfficePdfBridge, OfficePdfStatus};
use eframe::egui::{
    self, ColorImage, CornerRadius, CursorIcon, Margin, RichText, ScrollArea, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2,
};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SlideData {
    pub title: String,
    pub body_lines: Vec<String>,
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct DocBlock {
    pub is_heading: bool,
    pub text: String,
}

pub struct OfficeViewerState {
    pub path: PathBuf,
    pub kind: OfficeKind,
    pub format_name: String,
    pub is_presentation: bool,
    pub slides: Vec<SlideData>,
    pub current_slide: usize,
    pub show_notes: bool,
    pub blocks: Vec<DocBlock>,
    pub search_query: String,
    pub media_images: Vec<(String, Vec<u8>)>,
    pub media_textures: Vec<Option<TextureHandle>>,
    pub summary_kv: Vec<(String, String)>,
    pub pdf_bridge: OfficePdfBridge,
    pub prefer_pdf_view: bool,
}

impl OfficeViewerState {
    pub fn load(path: &Path, kind: OfficeKind, format_name: String) -> Self {
        let raw = std::fs::read(path).unwrap_or_default();
        let mut slides = Vec::new();
        let mut blocks = Vec::new();
        let mut media_images = Vec::new();
        let mut summary_kv = vec![
            ("FORMAT".into(), format_name.clone()),
            ("FILE SIZE".into(), format!("{:.1} KB", raw.len() as f64 / 1024.0)),
        ];

        let is_presentation = matches!(kind, OfficeKind::PowerPoint | OfficeKind::OdpPresentation | OfficeKind::Keynote);

        match kind {
            OfficeKind::PowerPoint => parse_pptx(&raw, &mut slides, &mut media_images, &mut summary_kv),
            OfficeKind::OdpPresentation => parse_odp(&raw, &mut slides, &mut summary_kv),
            OfficeKind::WordDoc => parse_docx(&raw, &mut blocks, &mut media_images, &mut summary_kv),
            OfficeKind::OdtDoc => parse_odt(&raw, &mut blocks, &mut summary_kv),
            OfficeKind::Epub => parse_epub(&raw, &mut blocks, &mut summary_kv),
            OfficeKind::Xps => parse_xps(&raw, &mut blocks, &mut summary_kv),
            OfficeKind::Idml | OfficeKind::Publisher | OfficeKind::Keynote => {
                parse_generic_zip_text(&raw, &mut blocks, &mut summary_kv);
            }
        }

        let media_textures = vec![None; media_images.len()];

        let pdf_cat = match kind {
            OfficeKind::PowerPoint | OfficeKind::OdpPresentation => Some(OfficeDocCategory::PowerPoint),
            OfficeKind::WordDoc | OfficeKind::OdtDoc => Some(OfficeDocCategory::Word),
            _ => None,
        };
        let pdf_bridge = match pdf_cat {
            Some(cat) => OfficePdfBridge::spawn(path, cat),
            None => OfficePdfBridge::disabled(),
        };

        Self {
            path: path.to_path_buf(),
            kind,
            format_name,
            is_presentation,
            slides,
            current_slide: 0,
            show_notes: false,
            blocks,
            search_query: String::new(),
            media_images,
            media_textures,
            summary_kv,
            pdf_bridge,
            prefer_pdf_view: pdf_cat.is_some(),
        }
    }
}

fn extract_xml_text_paragraphs(xml: &str, para_tag: &[u8], text_tag: &[u8]) -> Vec<String> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_t = false;

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == para_tag {
                    cur.clear();
                } else if n.as_ref() == text_tag {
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
                if n.as_ref() == text_tag {
                    in_t = false;
                } else if n.as_ref() == para_tag {
                    let trimmed = cur.trim().to_string();
                    if !trimmed.is_empty() {
                        out.push(trimmed);
                    }
                    cur.clear();
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn parse_pptx(
    raw: &[u8],
    slides: &mut Vec<SlideData>,
    media: &mut Vec<(String, Vec<u8>)>,
    kv: &mut Vec<(String, String)>,
) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(raw)) else { return };
    let mut slide_files: Vec<(usize, String)> = Vec::new();
    for i in 0..zip.len() {
        if let Ok(f) = zip.by_index(i) {
            let n = f.name().to_string();
            if n.starts_with("ppt/slides/slide") && n.ends_with(".xml") {
                let num: usize = n
                    .trim_start_matches("ppt/slides/slide")
                    .trim_end_matches(".xml")
                    .parse()
                    .unwrap_or(9999);
                slide_files.push((num, n));
            } else if n.starts_with("ppt/media/") && media.len() < 16 {
                let low = n.to_ascii_lowercase();
                if low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") {
                    let mut b = Vec::new();
                    let _ = f.take(4 * 1024 * 1024).read_to_end(&mut b);
                    media.push((n, b));
                }
            }
        }
    }
    slide_files.sort_by_key(|(num, _)| *num);

    for (num, path) in slide_files {
        let mut xml = String::new();
        if let Ok(mut f) = zip.by_name(&path) {
            let _ = f.read_to_string(&mut xml);
        }
        let mut lines = extract_xml_text_paragraphs(&xml, b"p", b"t");
        let title = if !lines.is_empty() {
            lines.remove(0)
        } else {
            format!("Slide {}", num)
        };

        let notes_path = format!("ppt/notesSlides/notesSlide{}.xml", num);
        let notes = if let Ok(mut nf) = zip.by_name(&notes_path) {
            let mut nxml = String::new();
            let _ = nf.read_to_string(&mut nxml);
            extract_xml_text_paragraphs(&nxml, b"p", b"t").join("\n")
        } else {
            String::new()
        };

        slides.push(SlideData {
            title,
            body_lines: lines,
            notes,
        });
    }
    kv.push(("SLIDES".into(), slides.len().to_string()));
    kv.push(("EMBEDDED MEDIA".into(), media.len().to_string()));
}

fn parse_odp(raw: &[u8], slides: &mut Vec<SlideData>, kv: &mut Vec<(String, String)>) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(raw)) else { return };
    let Ok(mut f) = zip.by_name("content.xml") else { return };
    let mut xml = String::new();
    let _ = f.read_to_string(&mut xml);
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut in_page = false;
    let mut in_p = false;
    let mut page_lines: Vec<String> = Vec::new();
    let mut cur = String::new();

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"page" {
                    in_page = true;
                    page_lines.clear();
                } else if in_page && n.as_ref() == b"p" {
                    in_p = true;
                    cur.clear();
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_p => {
                if let Ok(u) = t.unescape() {
                    cur.push_str(&u);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"p" && in_p {
                    in_p = false;
                    let tr = cur.trim().to_string();
                    if !tr.is_empty() {
                        page_lines.push(tr);
                    }
                } else if n.as_ref() == b"page" && in_page {
                    in_page = false;
                    let title = if !page_lines.is_empty() {
                        page_lines.remove(0)
                    } else {
                        format!("Slide {}", slides.len() + 1)
                    };
                    slides.push(SlideData {
                        title,
                        body_lines: page_lines.clone(),
                        notes: String::new(),
                    });
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    kv.push(("SLIDES".into(), slides.len().to_string()));
}

fn parse_docx(
    raw: &[u8],
    blocks: &mut Vec<DocBlock>,
    media: &mut Vec<(String, Vec<u8>)>,
    kv: &mut Vec<(String, String)>,
) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(raw)) else { return };
    if let Ok(mut doc) = zip.by_name("word/document.xml") {
        let mut xml = String::new();
        let _ = doc.read_to_string(&mut xml);
        for line in extract_xml_text_paragraphs(&xml, b"p", b"t") {
            let is_heading = line.len() < 72 && !line.ends_with('.');
            blocks.push(DocBlock { is_heading, text: line });
        }
    }
    for i in 0..zip.len() {
        if let Ok(f) = zip.by_index(i) {
            let n = f.name().to_string();
            if n.starts_with("word/media/") && media.len() < 12 {
                let low = n.to_ascii_lowercase();
                if low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") {
                    let mut b = Vec::new();
                    let _ = f.take(4 * 1024 * 1024).read_to_end(&mut b);
                    media.push((n, b));
                }
            }
        }
    }
    kv.push(("PARAGRAPHS".into(), blocks.len().to_string()));
    kv.push(("EMBEDDED IMAGES".into(), media.len().to_string()));
}

fn parse_odt(raw: &[u8], blocks: &mut Vec<DocBlock>, kv: &mut Vec<(String, String)>) {
    let xml = if raw.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(raw)) else { return };
        let Ok(mut f) = zip.by_name("content.xml") else { return };
        let mut s = String::new();
        let _ = f.read_to_string(&mut s);
        s
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut in_text = false;
    let mut is_h = false;
    let mut cur = String::new();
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
                if (n.as_ref() == b"h" || n.as_ref() == b"p") && in_text {
                    in_text = false;
                    let tr = cur.trim().to_string();
                    if !tr.is_empty() {
                        blocks.push(DocBlock { is_heading: is_h, text: tr });
                    }
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    kv.push(("BLOCKS".into(), blocks.len().to_string()));
}

fn parse_epub(raw: &[u8], blocks: &mut Vec<DocBlock>, kv: &mut Vec<(String, String)>) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(raw)) else { return };
    let mut htmls: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            l.ends_with(".xhtml") || l.ends_with(".html") || l.ends_with(".htm")
        })
        .collect();
    htmls.sort();
    kv.push(("CHAPTER FILES".into(), htmls.len().to_string()));

    for h in htmls.into_iter().take(40) {
        if let Ok(f) = zip.by_name(&h) {
            let mut s = String::new();
            let _ = f.take(512 * 1024).read_to_string(&mut s);
            let mut r = quick_xml::Reader::from_str(&s);
            let mut buf = Vec::new();
            let mut in_h = false;
            let mut in_p = false;
            let mut cur = String::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(quick_xml::events::Event::Start(e)) => {
                        let n = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                        if matches!(n.as_str(), "h1" | "h2" | "h3") {
                            in_h = true;
                            cur.clear();
                        } else if n == "p" {
                            in_p = true;
                            cur.clear();
                        }
                    }
                    Ok(quick_xml::events::Event::Text(t)) if in_h || in_p => {
                        if let Ok(u) = t.unescape() {
                            cur.push_str(&u);
                        }
                    }
                    Ok(quick_xml::events::Event::End(e)) => {
                        let n = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                        if matches!(n.as_str(), "h1" | "h2" | "h3") && in_h {
                            in_h = false;
                            let tr = cur.trim().to_string();
                            if !tr.is_empty() {
                                blocks.push(DocBlock { is_heading: true, text: tr });
                            }
                        } else if n == "p" && in_p {
                            in_p = false;
                            let tr = cur.trim().to_string();
                            if !tr.is_empty() {
                                blocks.push(DocBlock { is_heading: false, text: tr });
                            }
                        }
                    }
                    Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                    _ => {}
                }
                buf.clear();
            }
        }
    }
}

fn parse_xps(raw: &[u8], blocks: &mut Vec<DocBlock>, kv: &mut Vec<(String, String)>) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(raw)) else { return };
    let mut pages: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.to_ascii_lowercase().ends_with(".fpage"))
        .collect();
    pages.sort();
    kv.push(("XPS PAGES".into(), pages.len().to_string()));
    for (idx, pg) in pages.into_iter().take(50).enumerate() {
        blocks.push(DocBlock {
            is_heading: true,
            text: format!("Page {}", idx + 1),
        });
        if let Ok(f) = zip.by_name(&pg) {
            let mut xml = String::new();
            let _ = f.take(512 * 1024).read_to_string(&mut xml);
            let mut r = quick_xml::Reader::from_str(&xml);
            let mut buf = Vec::new();
            let mut page_txt = String::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(quick_xml::events::Event::Empty(e)) | Ok(quick_xml::events::Event::Start(e)) => {
                        if e.local_name().as_ref() == b"Glyphs" {
                            for a in e.attributes().flatten() {
                                if a.key.as_ref() == b"UnicodeString" {
                                    page_txt.push_str(&String::from_utf8_lossy(&a.value));
                                    page_txt.push(' ');
                                }
                            }
                        }
                    }
                    Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                    _ => {}
                }
                buf.clear();
            }
            if !page_txt.trim().is_empty() {
                blocks.push(DocBlock {
                    is_heading: false,
                    text: page_txt.trim().to_string(),
                });
            }
        }
    }
}

fn parse_generic_zip_text(raw: &[u8], blocks: &mut Vec<DocBlock>, kv: &mut Vec<(String, String)>) {
    if let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(raw)) {
        kv.push(("CONTAINER ENTRIES".into(), zip.len().to_string()));
        for i in 0..zip.len().min(30) {
            if let Ok(f) = zip.by_index(i) {
                let n = f.name().to_string();
                if n.ends_with(".xml") && n.contains("Story") {
                    let mut xml = String::new();
                    let _ = f.take(256 * 1024).read_to_string(&mut xml);
                    for line in extract_xml_text_paragraphs(&xml, b"ParagraphStyleRange", b"Content") {
                        blocks.push(DocBlock { is_heading: false, text: line });
                    }
                }
            }
        }
    }
}

pub fn render_office_viewer(
    ui: &mut Ui,
    state: &mut OfficeViewerState,
    theme_cfg: &ThemeConfig,
    p: &Palette,
) {
    state.pdf_bridge.poll(ui.ctx());
    let has_pdf_option = !matches!(state.pdf_bridge.status, OfficePdfStatus::Idle);
    let pdf_active = state.prefer_pdf_view
        && (state.pdf_bridge.is_ready()
            || matches!(state.pdf_bridge.status, OfficePdfStatus::Converting));

    // Mode switcher bar for Word & PowerPoint (High-Fidelity PDF Page View vs Native View)
    if has_pdf_option {
        egui::Frame::NONE
            .fill(p.bg_surface)
            .inner_margin(Margin::symmetric(16, 6))
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let pdf_lbl = if matches!(state.pdf_bridge.status, OfficePdfStatus::Converting) {
                        "PAGE VIEW (RENDERING...)"
                    } else {
                        "PAGE VIEW (EXACT LAYOUT)"
                    };
                    if pill_button(ui, pdf_lbl, pdf_active, p).clicked()
                        && !matches!(state.pdf_bridge.status, OfficePdfStatus::Unavailable(_))
                    {
                        state.prefer_pdf_view = true;
                    }
                    if pill_button(ui, "NATIVE VIEW", !pdf_active, p).clicked() {
                        state.prefer_pdf_view = false;
                    }
                    if let OfficePdfStatus::Unavailable(ref msg) = state.pdf_bridge.status {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(msg)
                                .monospace()
                                .size(10.0)
                                .color(p.text_muted),
                        );
                    }
                });
            });
    }

    if pdf_active {
        state.pdf_bridge.render_pdf_stage(ui, theme_cfg, p);
        return;
    }

    // Enable drag-highlighting & Ctrl+C text selection across all Office slides and documents!
    ui.style_mut().interaction.selectable_labels = true;

    // Lazily decode embedded PPTX / DOCX media images into egui textures for Native View!
    for i in 0..state.media_images.len().min(16) {
        if state.media_textures[i].is_none() {
            if let Ok(dyn_img) = image::load_from_memory(&state.media_images[i].1) {
                let rgba = dyn_img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
                let handle = ui.ctx().load_texture(
                    format!("ufo_office_media_{}_{}", state.media_images[i].0, i),
                    ci,
                    TextureOptions::LINEAR,
                );
                state.media_textures[i] = Some(handle);
            }
        }
    }
    // ── Presentation Deck Stage (PPTX / ODP) ──
    if state.is_presentation && !state.slides.is_empty() {
        // Keyboard Left / Right slide navigation
        if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) && state.current_slide + 1 < state.slides.len() {
            state.current_slide += 1;
        }
        if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) && state.current_slide > 0 {
            state.current_slide -= 1;
        }

        // Top presentation control bar
        egui::Frame::NONE
            .fill(p.bg_surface)
            .inner_margin(Margin::symmetric(16, 8))
            .stroke(Stroke::new(1.0_f32, p.border_subtle))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let prev_r = ui
                        .add(
                            egui::Button::new(RichText::new(format!("{} PREV", egui_phosphor::regular::CARET_LEFT)).size(11.0).color(p.text_primary))
                                .fill(p.bg_surface_alt)
                                .corner_radius(CornerRadius::same(13)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if prev_r.clicked() && state.current_slide > 0 {
                        state.current_slide -= 1;
                    }
                    ui.label(
                        RichText::new(format!("SLIDE {} / {}", state.current_slide + 1, state.slides.len()))
                            .monospace()
                            .size(11.0)
                            .strong()
                            .color(p.accent),
                    );
                    let next_r = ui
                        .add(
                            egui::Button::new(RichText::new(format!("NEXT {}", egui_phosphor::regular::CARET_RIGHT)).size(11.0).color(p.text_primary))
                                .fill(p.bg_surface_alt)
                                .corner_radius(CornerRadius::same(13)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if next_r.clicked() && state.current_slide + 1 < state.slides.len() {
                        state.current_slide += 1;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let notes_r = ui
                            .add(
                                egui::Button::new(
                                    RichText::new("SPEAKER NOTES")
                                        .monospace()
                                        .size(10.5)
                                        .color(if state.show_notes { p.on_accent } else { p.text_primary }),
                                )
                                .fill(if state.show_notes { p.accent } else { p.bg_surface_alt })
                                .corner_radius(CornerRadius::same(13)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand);
                        track_tooltip(&notes_r, "TOGGLE SPEAKER NOTES");
                        if notes_r.clicked() {
                            state.show_notes = !state.show_notes;
                        }
                        if let Some(slide) = state.slides.get(state.current_slide) {
                            let cp_r = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("{} COPY SLIDE", egui_phosphor::regular::COPY))
                                            .monospace()
                                            .size(10.5)
                                            .color(p.text_primary),
                                    )
                                    .fill(p.bg_surface_alt)
                                    .corner_radius(CornerRadius::same(13)),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            track_tooltip(&cp_r, "COPY CURRENT SLIDE TEXT");
                            if cp_r.clicked() {
                                let mut txt = slide.title.clone();
                                for line in &slide.body_lines {
                                    txt.push_str("
• ");
                                    txt.push_str(line);
                                }
                                if !slide.notes.is_empty() {
                                    txt.push_str("

Notes:
");
                                    txt.push_str(&slide.notes);
                                }
                                ui.ctx().copy_text(txt);
                            }
                        }
                    });
                });
            });

        // 16:9 Slide Canvas
        ScrollArea::vertical()
            .id_salt(("slide_stage_scroll", &state.path))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::viewers::text_common::handle_middle_or_alt_pan(ui);
                egui::Frame::NONE
                    .inner_margin(Margin::symmetric(28, 22))
                    .show(ui, |ui| {
                        if let Some(slide) = state.slides.get(state.current_slide) {
                            let max_w = ui.available_width().min(880.0);
                            egui::Frame::NONE
                                .fill(p.bg_surface)
                                .stroke(Stroke::new(1.5_f32, p.accent))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(Margin::same(32))
                                .show(ui, |ui| {
                                    ui.set_min_size(Vec2::new(max_w - 64.0, (max_w * 0.52).min(460.0)));
                                    ui.label(
                                        RichText::new(&slide.title)
                                            .size(26.0)
                                            .strong()
                                            .color(p.accent),
                                    );
                                    ui.add_space(16.0);
                                    for line in &slide.body_lines {
                                        ui.label(
                                            RichText::new(format!("•  {}", line))
                                                .size(15.5)
                                                .color(p.text_primary),
                                        );
                                        ui.add_space(6.0);
                                    }
                                    // Show embedded deck media on the slide if present
                                    if let Some(Some(tex)) = state.media_textures.get(state.current_slide) {
                                        ui.add_space(12.0);
                                        let sz = tex.size_vec2();
                                        let sc = ((max_w - 96.0) / sz.x.max(1.0)).min(260.0 / sz.y.max(1.0)).min(1.0);
                                        ui.add(egui::Image::new(tex).fit_to_exact_size(sz * sc));
                                    }
                                });

                            if state.show_notes && !slide.notes.is_empty() {
                                ui.add_space(12.0);
                                egui::Frame::NONE
                                    .fill(p.bg_surface_alt)
                                    .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("SPEAKER NOTES").monospace().size(10.0).color(p.accent));
                                        ui.add_space(4.0);
                                        ui.label(RichText::new(&slide.notes).size(12.5).color(p.text_secondary));
                                    });
                            }
                        }

                        // Slide selector pills
                        ui.add_space(14.0);
                        ui.horizontal_wrapped(|ui| {
                            for i in 0..state.slides.len() {
                                let act = i == state.current_slide;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("{}", i + 1))
                                                .monospace()
                                                .size(10.5)
                                                .color(if act { p.on_accent } else { p.text_primary }),
                                        )
                                        .fill(if act { p.accent } else { p.bg_surface })
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(Vec2::new(28.0, 24.0)),
                                    )
                                    .clicked()
                                {
                                    state.current_slide = i;
                                }
                            }
                        });
                    });
            });
        return;
    }

    // ── Rich Office / Publishing Document Reader (DOCX, ODT, EPUB, XPS, IDML) ──
    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(16, 8))
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}  ·  {} BLOCKS", state.format_name.to_uppercase(), state.blocks.len()))
                        .monospace()
                        .size(11.0)
                        .strong()
                        .color(p.accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cp_r = ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{} COPY ALL", egui_phosphor::regular::COPY))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.text_primary),
                            )
                            .fill(p.bg_surface_alt)
                            .corner_radius(CornerRadius::same(13)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    track_tooltip(&cp_r, "COPY ALL DOCUMENT TEXT TO CLIPBOARD");
                    if cp_r.clicked() {
                        let all_txt: String = state
                            .blocks
                            .iter()
                            .map(|b| b.text.as_str())
                            .collect::<Vec<_>>()
                            .join("

");
                        ui.ctx().copy_text(all_txt);
                    }
                    pill_search_bar(ui, &mut state.search_query, "Search document...", 230.0, false, p);
                });
            });
        });

    let q = state.search_query.trim().to_ascii_lowercase();
    ScrollArea::vertical()
        .id_salt(("office_doc_scroll", &state.path))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(28, 20))
                .show(ui, |ui| {
                    if state.blocks.is_empty() {
                        ui.label(RichText::new("DOCUMENT SUMMARY").monospace().size(11.0).strong().color(p.accent));
                        for (k, v) in &state.summary_kv {
                            ui.label(RichText::new(format!("{}: {}", k, v)).monospace().size(11.5).color(p.text_primary));
                        }
                    } else {
                        for blk in &state.blocks {
                            if !q.is_empty() && !blk.text.to_ascii_lowercase().contains(&q) {
                                continue;
                            }
                            if blk.is_heading {
                                ui.add_space(8.0);
                                ui.label(RichText::new(&blk.text).size(17.5).strong().color(p.accent));
                                ui.add_space(4.0);
                            } else {
                                ui.label(RichText::new(&blk.text).size(13.5).color(p.text_primary));
                                ui.add_space(6.0);
                            }
                        }
                    }

                    // Embedded images gallery (DOCX / PPTX)
                    if !state.media_images.is_empty() {
                        ui.add_space(16.0);
                        ui.label(RichText::new(format!("EMBEDDED MEDIA ({})", state.media_images.len())).monospace().size(11.0).strong().color(p.accent));
                        ui.add_space(8.0);
                        for i in 0..state.media_images.len() {
                            if state.media_textures[i].is_none() {
                                if let Ok(img) = image::load_from_memory(&state.media_images[i].1) {
                                    let rgba = img.to_rgba8();
                                    let ci = ColorImage::from_rgba_unmultiplied(
                                        [rgba.width() as usize, rgba.height() as usize],
                                        rgba.as_raw(),
                                    );
                                    state.media_textures[i] = Some(ui.ctx().load_texture(
                                        format!("office_img_{}", i),
                                        ci,
                                        TextureOptions::LINEAR,
                                    ));
                                }
                            }
                            if let Some(ref tex) = state.media_textures[i] {
                                let sz = tex.size_vec2();
                                let sc = (ui.available_width().min(620.0) / sz.x.max(1.0)).min(1.0);
                                ui.image((tex.id(), sz * sc));
                                ui.add_space(8.0);
                            }
                        }
                    }
                });
        });
}

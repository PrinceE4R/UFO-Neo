use crate::theme::Palette;
use crate::viewers::text_common::TextViewOptions;
use eframe::egui::{self, FontId, Margin, ScrollArea, Stroke, TextFormat, Ui};
use egui::text::LayoutJob;

#[derive(Debug, Clone)]
struct RtfStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    font_size_half_pt: f32,
    skip_group: bool,
}

impl Default for RtfStyle {
    fn default() -> Self {
        Self {
            bold: false,
            italic: false,
            underline: false,
            font_size_half_pt: 28.0, // 14pt default
            skip_group: false,
        }
    }
}

#[derive(Debug, Clone)]
struct RtfSpan {
    text: String,
    bold: bool,
    italic: bool,
    underline: bool,
    size_pt: f32,
}

/// Parse RTF source into styled paragraphs and render them cleanly.
pub fn render_rtf(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    let paragraphs = parse_rtf_paragraphs(source);

    (if opts.wrap {
        ScrollArea::vertical().auto_shrink([false, false]).drag_to_scroll(false)
    } else {
        ScrollArea::both().auto_shrink([false, false]).drag_to_scroll(false)
    })
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            ui.style_mut().wrap_mode = Some(if opts.wrap {
                egui::TextWrapMode::Wrap
            } else {
                egui::TextWrapMode::Extend
            });
            egui::Frame::new()
                .inner_margin(Margin::symmetric(28, 18))
                .show(ui, |ui| {
                    if opts.wrap { ui.set_max_width(860.0); }
                    if paragraphs.is_empty() {
                        ui.label(
                            egui::RichText::new("No readable text content found in this RTF document.")
                                .color(p.text_muted),
                        );
                        return;
                    }

                    let scale = opts.font_size / 14.0;
                    for para in paragraphs {
                        if para.is_empty() {
                            ui.add_space(8.0);
                            continue;
                        }
                        let mut job = LayoutJob::default();
                        for span in para {
                            let sz = (span.size_pt * scale).clamp(10.0, 42.0);
                            let mut fmt = TextFormat {
                                font_id: FontId::proportional(sz),
                                color: if span.bold { p.accent } else { p.text_primary },
                                italics: span.italic,
                                ..Default::default()
                            };
                            if span.underline {
                                fmt.underline = Stroke::new(1.0_f32, p.text_secondary);
                            }
                            job.append(&span.text, 0.0, fmt);
                        }
                        ui.label(job);
                        ui.add_space(4.0);
                    }
                });
        });
}

fn parse_rtf_paragraphs(src: &str) -> Vec<Vec<RtfSpan>> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let mut stack: Vec<RtfStyle> = vec![RtfStyle::default()];
    let mut paragraphs: Vec<Vec<RtfSpan>> = vec![Vec::new()];

    let push_text = |paragraphs: &mut Vec<Vec<RtfSpan>>, style: &RtfStyle, s: &str| {
        if style.skip_group || s.is_empty() {
            return;
        }
        let para = paragraphs.last_mut().unwrap();
        let size_pt = (style.font_size_half_pt / 2.0).clamp(9.0, 36.0);
        if let Some(last) = para.last_mut() {
            if last.bold == style.bold
                && last.italic == style.italic
                && last.underline == style.underline
                && (last.size_pt - size_pt).abs() < 0.1
            {
                last.text.push_str(s);
                return;
            }
        }
        para.push(RtfSpan {
            text: s.to_string(),
            bold: style.bold,
            italic: style.italic,
            underline: style.underline,
            size_pt,
        });
    };

    while i < len {
        let b = bytes[i];
        match b {
            b'{' => {
                let top = stack.last().cloned().unwrap_or_default();
                stack.push(top);
                i += 1;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= len {
                    break;
                }
                let next = bytes[i];
                if next == b'\\' || next == b'{' || next == b'}' {
                    let ch = next as char;
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    if let Some(style) = stack.last() {
                        push_text(&mut paragraphs, style, s);
                    }
                    i += 1;
                } else if next == b'*' {
                    if let Some(style) = stack.last_mut() {
                        style.skip_group = true;
                    }
                    i += 1;
                } else if next == b'\'' {
                    // Hex escape \'hh
                    if i + 2 < len {
                        if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                            if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                                let byte_buf = [val];
                            let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(&byte_buf);
                                if let Some(style) = stack.last() {
                                    push_text(&mut paragraphs, style, &cow);
                                }
                            }
                        }
                        i += 3;
                    } else {
                        i += 1;
                    }
                } else if next == b'~' {
                    if let Some(style) = stack.last() {
                        push_text(&mut paragraphs, style, "\u{00A0}");
                    }
                    i += 1;
                } else if next == b'-' || next == b'_' {
                    if let Some(style) = stack.last() {
                        push_text(&mut paragraphs, style, "-");
                    }
                    i += 1;
                } else if next.is_ascii_alphabetic() {
                    let word_start = i;
                    while i < len && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = std::str::from_utf8(&bytes[word_start..i]).unwrap_or("");

                    // Optional numeric parameter
                    let num_start = i;
                    if i < len && bytes[i] == b'-' {
                        i += 1;
                    }
                    while i < len && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    let param: Option<i32> = if i > num_start {
                        std::str::from_utf8(&bytes[num_start..i])
                            .ok()
                            .and_then(|s| s.parse().ok())
                    } else {
                        None
                    };

                    // Delimiter space after control word is consumed.
                    if i < len && bytes[i] == b' ' {
                        i += 1;
                    }

                    if let Some(style) = stack.last_mut() {
                        match word {
                            "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict"
                            | "header" | "footer" | "listtable" | "listoverridetable"
                            | "revtbl" | "rsidtbl" | "generator" | "xmlnstbl" => {
                                style.skip_group = true;
                            }
                            "b" => style.bold = param.unwrap_or(1) != 0,
                            "i" => style.italic = param.unwrap_or(1) != 0,
                            "ul" => style.underline = param.unwrap_or(1) != 0,
                            "ulnone" => style.underline = false,
                            "fs" => {
                                if let Some(sz) = param {
                                    if sz > 0 {
                                        style.font_size_half_pt = sz as f32;
                                    }
                                }
                            }
                            "plain" | "pard" => {
                                style.bold = false;
                                style.italic = false;
                                style.underline = false;
                                style.font_size_half_pt = 28.0;
                            }
                            "par" | "line" => {
                                if !style.skip_group {
                                    paragraphs.push(Vec::new());
                                }
                            }
                            "tab" => {
                                let st = style.clone();
                                push_text(&mut paragraphs, &st, "    ");
                            }
                            "u" => {
                                if let Some(code) = param {
                                    let cp = if code < 0 {
                                        (code + 65536) as u32
                                    } else {
                                        code as u32
                                    };
                                    if let Some(ch) = char::from_u32(cp) {
                                        let mut buf = [0u8; 4];
                                        let st = style.clone();
                                        push_text(&mut paragraphs, &st, ch.encode_utf8(&mut buf));
                                    }
                                    // Skip replacement fallback char (commonly `?`)
                                    if i < len && bytes[i] == b'?' {
                                        i += 1;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    i += 1;
                }
            }
            _ => {
                // Collect plain UTF-8 chunk
                let start = i;
                while i < len && !matches!(bytes[i], b'{' | b'}' | b'\\' | b'\r' | b'\n') {
                    i += 1;
                }
                let text = String::from_utf8_lossy(&bytes[start..i]);
                if let Some(style) = stack.last() {
                    push_text(&mut paragraphs, style, &text);
                }
            }
        }
    }

    // Trim leading/trailing empty paragraphs
    while paragraphs.last().is_some_and(|p| p.is_empty()) && paragraphs.len() > 1 {
        paragraphs.pop();
    }
    paragraphs
}

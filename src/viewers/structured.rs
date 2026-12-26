use crate::detector::TextKind;
use crate::theme::{pill_button, Palette};
use crate::viewers::text_common::TextViewOptions;
use base64::Engine;
use eframe::egui::{self, CornerRadius, Margin, ScrollArea, Stroke, Ui};
use quick_xml::events::Event as XmlEvent;
use quick_xml::Reader as XmlReader;

/// Render structured text formats: `.eml`, `.mbox`, `.vcf`, `.ics`/`.ical`/`.vcs`, `.fb2`, `.mht`/`.mhtml`.
pub fn render_structured(
    ui: &mut Ui,
    source: &str,
    kind: TextKind,
    opts: &mut TextViewOptions,
    p: &Palette,
) {
    match kind {
        TextKind::Email => render_email(ui, source, opts, p),
        TextKind::Mailbox => render_mbox(ui, source, opts, p),
        TextKind::VCard => render_vcard(ui, source, opts, p),
        TextKind::Calendar => render_calendar(ui, source, opts, p),
        TextKind::FictionBook => render_fb2(ui, source, opts, p),
        TextKind::WebArchive => render_mhtml(ui, source, opts, p),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Email (.eml) & Mailbox (.mbox)
// ---------------------------------------------------------------------------
struct ParsedEmail {
    subject: String,
    from: String,
    to: String,
    cc: String,
    date: String,
    body: String,
    attachments: Vec<String>,
}

fn parse_email(raw: &str) -> ParsedEmail {
    let (header_block, body_raw) = raw.split_once("\n\n").unwrap_or((raw, ""));
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in header_block.lines() {
        if (line.starts_with(' ') || line.starts_with('\t')) && !headers.is_empty() {
            headers.last_mut().unwrap().1.push(' ');
            headers.last_mut().unwrap().1.push_str(line.trim());
        } else if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }

    let get_h = |key: &str| -> String {
        headers
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };

    let content_type = get_h("content-type");
    let encoding = get_h("content-transfer-encoding").to_ascii_lowercase();

    let mut body = String::new();
    let mut attachments = Vec::new();

    if let Some(boundary) = extract_boundary(&content_type) {
        let marker = format!("--{}", boundary);
        let mut html_fallback = String::new();
        for part in body_raw.split(&marker).skip(1) {
            if part.trim_start().starts_with("--") {
                break;
            }
            let part = part.trim_start_matches('\n');
            let (p_head, p_body) = part.split_once("\n\n").unwrap_or(("", part));
            let p_head_low = p_head.to_ascii_lowercase();
            let p_enc = extract_header_value(p_head, "content-transfer-encoding").to_ascii_lowercase();

            if p_head_low.contains("content-disposition: attachment") {
                let fname = extract_param(p_head, "filename").unwrap_or_else(|| "attachment".into());
                attachments.push(fname);
            } else if p_head_low.contains("text/plain") && body.is_empty() {
                body = decode_mime_body(p_body.trim(), &p_enc);
            } else if p_head_low.contains("text/html") && html_fallback.is_empty() {
                html_fallback = strip_html_tags(&decode_mime_body(p_body.trim(), &p_enc));
            }
        }
        if body.is_empty() {
            body = if !html_fallback.is_empty() {
                html_fallback
            } else {
                body_raw.trim().to_string()
            };
        }
    } else {
        let decoded = decode_mime_body(body_raw.trim(), &encoding);
        body = if content_type.to_ascii_lowercase().contains("text/html") {
            strip_html_tags(&decoded)
        } else {
            decoded
        };
    }

    ParsedEmail {
        subject: {
            let s = get_h("subject");
            if s.is_empty() { "(No Subject)".into() } else { s }
        },
        from: get_h("from"),
        to: get_h("to"),
        cc: get_h("cc"),
        date: get_h("date"),
        body,
        attachments,
    }
}

fn render_email(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    let mail = parse_email(source);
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
                .inner_margin(Margin::symmetric(24, 16))
                .show(ui, |ui| {
                    if opts.wrap { ui.set_max_width(860.0); }
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.0, p.border_strong))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(&mail.subject)
                                    .size(opts.font_size * 1.45)
                                    .color(p.text_primary)
                                    .strong(),
                            );
                            ui.add_space(8.0);
                            header_row(ui, "FROM", &mail.from, p);
                            header_row(ui, "TO", &mail.to, p);
                            if !mail.cc.is_empty() {
                                header_row(ui, "CC", &mail.cc, p);
                            }
                            header_row(ui, "DATE", &mail.date, p);
                            if !mail.attachments.is_empty() {
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new("ATTACHMENTS:").monospace().size(11.0).color(p.accent));
                                    for a in &mail.attachments {
                                        ui.label(
                                            egui::RichText::new(format!(" {} ", a))
                                                .monospace()
                                                .size(11.0)
                                                .color(p.on_accent)
                                                .background_color(p.accent),
                                        );
                                    }
                                });
                            }
                        });

                    ui.add_space(14.0);
                    ui.label(
                        egui::RichText::new(&mail.body)
                            .size(opts.font_size)
                            .color(p.text_primary),
                    );
                });
        });
}

fn render_mbox(ui: &mut Ui, source: &str, opts: &mut TextViewOptions, p: &Palette) {
    // Split messages on lines starting with "From "
    let mut messages: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in source.lines() {
        if line.starts_with("From ") && !current.trim().is_empty() {
            messages.push(std::mem::take(&mut current));
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        messages.push(current);
    }

    if messages.is_empty() {
        ui.label("Empty MBOX archive.");
        return;
    }

    if opts.selected_mbox_index >= messages.len() {
        opts.selected_mbox_index = 0;
    }

    egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!("MESSAGES ({})", messages.len()))
                        .monospace()
                        .size(11.0)
                        .color(p.text_muted),
                );
                for idx in 0..messages.len().min(20) {
                    if pill_button(
                        ui,
                        &format!("#{}", idx + 1),
                        opts.selected_mbox_index == idx,
                        p,
                    )
                    .clicked()
                    {
                        opts.selected_mbox_index = idx;
                    }
                }
            });
        });

    let selected = &messages[opts.selected_mbox_index];
    // Strip the mbox envelope "From ..." first line before RFC 5322 parsing
    let body_msg = selected
        .split_once('\n')
        .map(|(_, rest)| rest)
        .unwrap_or(selected);
    render_email(ui, body_msg, opts, p);
}

// ---------------------------------------------------------------------------
// vCard (.vcf)
// ---------------------------------------------------------------------------
fn render_vcard(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    let mut cards: Vec<Vec<(String, String)>> = Vec::new();
    let mut cur: Vec<(String, String)> = Vec::new();
    let mut in_card = false;

    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VCARD") {
            in_card = true;
            cur.clear();
        } else if trimmed.eq_ignore_ascii_case("END:VCARD") {
            if !cur.is_empty() {
                cards.push(std::mem::take(&mut cur));
            }
            in_card = false;
        } else if in_card {
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = k.split(';').next().unwrap_or(k).to_ascii_uppercase();
                cur.push((key, v.replace("\\n", "\n").replace("\\,", ",")));
            }
        }
    }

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
                .inner_margin(Margin::symmetric(24, 16))
                .show(ui, |ui| {
                    if opts.wrap { ui.set_max_width(820.0); }
                    for (idx, card) in cards.iter().enumerate() {
                        let name = card
                            .iter()
                            .find(|(k, _)| k == "FN")
                            .map(|(_, v)| v.as_str())
                            .unwrap_or("Contact");

                        egui::Frame::new()
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0, p.border_strong))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(16))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("CONTACT #{:02}", idx + 1))
                                            .monospace()
                                            .size(10.5)
                                            .color(p.on_accent)
                                            .background_color(p.accent),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(name)
                                            .size(opts.font_size * 1.35)
                                            .color(p.text_primary)
                                            .strong(),
                                    );
                                });
                                ui.add_space(8.0);
                                for (k, v) in card {
                                    if matches!(k.as_str(), "VERSION" | "FN" | "N" | "PRODID") {
                                        continue;
                                    }
                                    let label = match k.as_str() {
                                        "TEL" => "PHONE",
                                        "EMAIL" => "EMAIL",
                                        "ORG" => "ORGANIZATION",
                                        "TITLE" => "TITLE",
                                        "ADR" => "ADDRESS",
                                        "URL" => "WEBSITE",
                                        "NOTE" => "NOTE",
                                        other => other,
                                    };
                                    header_row(ui, label, &v.replace(';', " ").trim(), p);
                                }
                            });
                        ui.add_space(10.0);
                    }
                });
        });
}

// ---------------------------------------------------------------------------
// iCalendar / vCalendar (.ics, .ical, .vcs)
// ---------------------------------------------------------------------------
fn render_calendar(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    let mut events: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut cur_kind = String::new();
    let mut cur_fields: Vec<(String, String)> = Vec::new();

    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(kind) = trimmed.strip_prefix("BEGIN:") {
            if matches!(kind, "VEVENT" | "VTODO" | "VJOURNAL") {
                cur_kind = kind.to_string();
                cur_fields.clear();
            }
        } else if let Some(kind) = trimmed.strip_prefix("END:") {
            if kind == cur_kind && !cur_kind.is_empty() {
                events.push((std::mem::take(&mut cur_kind), std::mem::take(&mut cur_fields)));
            }
        } else if !cur_kind.is_empty() {
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = k.split(';').next().unwrap_or(k).to_ascii_uppercase();
                cur_fields.push((key, v.replace("\\n", "\n").replace("\\,", ",")));
            }
        }
    }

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
                .inner_margin(Margin::symmetric(24, 16))
                .show(ui, |ui| {
                    if opts.wrap { ui.set_max_width(820.0); }
                    for (kind, fields) in &events {
                        let summary = fields
                            .iter()
                            .find(|(k, _)| k == "SUMMARY")
                            .map(|(_, v)| v.as_str())
                            .unwrap_or("Untitled Entry");

                        egui::Frame::new()
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0, p.border_strong))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(16))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(" {} ", kind))
                                            .monospace()
                                            .size(10.5)
                                            .color(p.on_accent)
                                            .background_color(p.accent),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(summary)
                                            .size(opts.font_size * 1.3)
                                            .color(p.text_primary)
                                            .strong(),
                                    );
                                });
                                ui.add_space(8.0);
                                for (k, v) in fields {
                                    match k.as_str() {
                                        "DTSTART" => header_row(ui, "START", &format_ical_time(v), p),
                                        "DTEND" => header_row(ui, "END", &format_ical_time(v), p),
                                        "LOCATION" => header_row(ui, "LOCATION", v, p),
                                        "STATUS" => header_row(ui, "STATUS", v, p),
                                        "ORGANIZER" => header_row(ui, "ORGANIZER", v.trim_start_matches("mailto:"), p),
                                        "DESCRIPTION" => {
                                            ui.add_space(6.0);
                                            ui.label(egui::RichText::new(v).size(opts.font_size).color(p.text_secondary));
                                        }
                                        _ => {}
                                    }
                                }
                            });
                        ui.add_space(10.0);
                    }
                });
        });
}

fn format_ical_time(raw: &str) -> String {
    if raw.len() >= 15 && raw.as_bytes()[8] == b'T' {
        format!(
            "{}-{}-{} {}:{} {}",
            &raw[0..4],
            &raw[4..6],
            &raw[6..8],
            &raw[9..11],
            &raw[11..13],
            if raw.ends_with('Z') { "UTC" } else { "" }
        )
        .trim()
        .to_string()
    } else if raw.len() == 8 {
        format!("{}-{}-{}", &raw[0..4], &raw[4..6], &raw[6..8])
    } else {
        raw.to_string()
    }
}

// ---------------------------------------------------------------------------
// FictionBook (.fb2 XML e-book)
// ---------------------------------------------------------------------------
fn render_fb2(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    let mut reader = XmlReader::from_str(source);
    reader.config_mut().trim_text(true);

    let mut book_title = String::new();
    let mut author_parts = Vec::new();
    let mut items: Vec<(bool, String)> = Vec::new(); // (is_heading, text)

    let mut tag_stack: Vec<String> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(XmlEvent::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                tag_stack.push(name);
            }
            Ok(XmlEvent::End(_)) => {
                tag_stack.pop();
            }
            Ok(XmlEvent::Text(e)) => {
                let raw_str = String::from_utf8_lossy(e.as_ref());
                let text = match quick_xml::escape::unescape(&raw_str) {
                    Ok(unescaped) => unescaped.trim().to_string(),
                    Err(_) => raw_str.trim().to_string(),
                };
                if text.is_empty() {
                    continue;
                }
                let cur = tag_stack.last().map(|s| s.as_str()).unwrap_or("");
                let in_body = tag_stack.iter().any(|t| t == "body");
                let in_title = tag_stack.iter().any(|t| t == "title");

                if !in_body {
                    match cur {
                        "book-title" => book_title = text,
                        "first-name" | "last-name" => author_parts.push(text),
                        _ => {}
                    }
                } else if in_title {
                    items.push((true, text));
                } else if matches!(cur, "p" | "v" | "subtitle" | "text-author") {
                    items.push((cur == "subtitle", text));
                }
            }
            Ok(XmlEvent::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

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
                .inner_margin(Margin::symmetric(32, 20))
                .show(ui, |ui| {
                    if opts.wrap { ui.set_max_width(820.0); }
                    if !book_title.is_empty() {
                        ui.label(
                            egui::RichText::new(&book_title)
                                .size(opts.font_size * 1.9)
                                .color(p.accent)
                                .strong(),
                        );
                    }
                    if !author_parts.is_empty() {
                        ui.label(
                            egui::RichText::new(format!("by {}", author_parts.join(" ")))
                                .size(opts.font_size * 1.05)
                                .color(p.text_secondary)
                                .italics(),
                        );
                    }
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(12.0);

                    for (is_heading, text) in items {
                        if is_heading {
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(text)
                                    .size(opts.font_size * 1.35)
                                    .color(p.text_primary)
                                    .strong(),
                            );
                            ui.add_space(4.0);
                        } else {
                            ui.label(
                                egui::RichText::new(text)
                                    .size(opts.font_size * 1.02)
                                    .color(p.text_primary),
                            );
                            ui.add_space(6.0);
                        }
                    }
                });
        });
}

// ---------------------------------------------------------------------------
// Web Archive (.mht, .mhtml)
// ---------------------------------------------------------------------------
fn render_mhtml(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    // MHTML shares the MIME multipart envelope with EML.
    render_email(ui, source, opts, p);
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------
fn header_row(ui: &mut Ui, label: &str, value: &str, p: &Palette) {
    if value.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format!("{:<12}", label))
                .monospace()
                .size(11.0)
                .color(p.accent)
                .strong(),
        );
        ui.label(egui::RichText::new(value).size(13.0).color(p.text_primary));
    });
}

fn extract_boundary(ct: &str) -> Option<String> {
    extract_param(ct, "boundary")
}

fn extract_param(header: &str, key: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let needle = format!("{}=", key);
    let idx = lower.find(&needle)?;
    let rest = &header[idx + needle.len()..];
    let val = if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next()?
    } else {
        rest.split(|c: char| c == ';' || c.is_whitespace()).next()?
    };
    Some(val.trim().to_string())
}

fn extract_header_value(headers: &str, key: &str) -> String {
    for line in headers.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case(key) {
                return v.trim().to_string();
            }
        }
    }
    String::new()
}

fn decode_mime_body(body: &str, encoding: &str) -> String {
    if encoding.contains("base64") {
        let cleaned: String = body.chars().filter(|c| !c.is_whitespace()).collect();
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&cleaned) {
            return String::from_utf8_lossy(&bytes).into_owned();
        }
    } else if encoding.contains("quoted-printable") {
        return decode_quoted_printable(body);
    }
    body.to_string()
}

fn decode_quoted_printable(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                    if let Ok(val) = u8::from_str_radix(hex, 16) {
                        out.push(val);
                        i += 3;
                        continue;
                    }
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
}

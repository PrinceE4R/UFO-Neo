use crate::image_cache::{render_embedded_image, resolve_local_path, ImageCache};
use crate::theme::{pill_button, Palette};
use crate::viewers::markdown::{render_code_card, render_table};
use crate::viewers::text_common::TextViewOptions;
use crate::viewers::ViewerAction;
use eframe::egui::{self, CornerRadius, Margin, ScrollArea, Sense, Stroke, Ui};
use std::path::Path;

#[derive(Debug)]
enum HtmlNode {
    Heading(usize, String),
    Paragraph(String),
    ListItem(String),
    BlockQuote(String),
    CodeBlock(String),
    Image { src: String, alt: String },
    Link { href: String, label: String },
    Table(Vec<Vec<String>>),
    Hr,
}

/// Native HTML document renderer supporting headings, paragraphs, lists, tables, code blocks,
/// local/base64 `<img>` images, clickable local links, and a 1-click external browser launch for JS/Canvas apps.
pub fn render_html(
    ui: &mut Ui,
    source: &str,
    full_path: &Path,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    opts: &TextViewOptions,
    p: &Palette,
) -> ViewerAction {
    let mut action = ViewerAction::default();
    let (title, has_scripts, nodes) = parse_html_nodes(source);

    let viewport_w = (ui.available_width() - 56.0).max(160.0);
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
                    if opts.wrap {
                        ui.set_max_width(viewport_w.min(900.0));
                    }

                    // Header banner for interactive JS/Canvas HTML files
                    if has_scripts {
                        egui::Frame::new()
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.7)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("HTML READER")
                                            .monospace()
                                            .size(10.5)
                                            .color(p.on_accent)
                                            .background_color(p.accent)
                                            .strong(),
                                    );
                                    ui.label(
                                        egui::RichText::new(
                                            "Static document view (scripts & WebGL disabled in native reader).",
                                        )
                                        .size(12.0)
                                        .color(p.text_secondary),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if pill_button(ui, "OPEN IN BROWSER", true, p).clicked()
                                            {
                                                open_in_system_browser(full_path);
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(12.0);
                    }

                    if !title.is_empty() {
                        ui.label(
                            egui::RichText::new(&title)
                                .size(opts.font_size * 1.9)
                                .color(p.text_primary)
                                .strong(),
                        );
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 2.0),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(rect, CornerRadius::same(1), p.accent);
                        ui.add_space(12.0);
                    }

                    if nodes.is_empty() {
                        ui.label(
                            egui::RichText::new(
                                "No static text or image nodes found in this HTML body (it may be rendered dynamically via JavaScript).",
                            )
                            .color(p.text_muted)
                            .size(opts.font_size),
                        );
                        return;
                    }

                    for node in nodes {
                        match node {
                            HtmlNode::Heading(lvl, txt) => {
                                ui.add_space(8.0);
                                let mult = match lvl {
                                    1 => 1.75,
                                    2 => 1.45,
                                    3 => 1.22,
                                    _ => 1.08,
                                };
                                ui.label(
                                    egui::RichText::new(txt)
                                        .size(opts.font_size * mult)
                                        .color(p.text_primary)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                            }
                            HtmlNode::Paragraph(txt) => {
                                ui.label(
                                    egui::RichText::new(txt)
                                        .size(opts.font_size)
                                        .color(p.text_primary),
                                );
                                ui.add_space(6.0);
                            }
                            HtmlNode::ListItem(txt) => {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new("•")
                                            .color(p.accent_text)
                                            .size(opts.font_size),
                                    );
                                    ui.label(
                                        egui::RichText::new(txt)
                                            .size(opts.font_size)
                                            .color(p.text_primary),
                                    );
                                });
                            }
                            HtmlNode::BlockQuote(txt) => {
                                egui::Frame::new()
                                    .fill(p.bg_surface)
                                    .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(txt)
                                                .size(opts.font_size)
                                                .color(p.text_secondary)
                                                .italics(),
                                        );
                                    });
                                ui.add_space(6.0);
                            }
                            HtmlNode::CodeBlock(code) => {
                                render_code_card(ui, &code, "code", opts, p);
                            }
                            HtmlNode::Image { src, alt } => {
                                render_embedded_image(ui, image_cache, base_dir, &src, &alt, p);
                            }
                            HtmlNode::Link { href, label } => {
                                let is_remote =
                                    href.starts_with("http://") || href.starts_with("https://");
                                let disp = if label.is_empty() { &href } else { &label };
                                let resp = ui
                                    .add(
                                        egui::Label::new(
                                            egui::RichText::new(format!("{} -> {}", disp, href))
                                                .size(opts.font_size * 0.94)
                                                .color(p.accent_text)
                                                .underline(),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if resp.clicked() {
                                    if is_remote {
                                        ui.ctx().open_url(egui::OpenUrl::new_tab(href));
                                    } else {
                                        let target = resolve_local_path(base_dir, &href);
                                        if target.exists() {
                                            action.open_file = Some(target);
                                        }
                                    }
                                }
                                ui.add_space(3.0);
                            }
                            HtmlNode::Table(rows) => {
                                render_table(ui, &rows, opts, p);
                            }
                            HtmlNode::Hr => {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(6.0);
                            }
                        }
                    }
                });
        });

    action
}

fn parse_html_nodes(html: &str) -> (String, bool, Vec<HtmlNode>) {
    let mut title = String::new();
    let mut has_scripts = false;
    let mut nodes: Vec<HtmlNode> = Vec::new();

    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let mut skip_tag: Option<String> = None;
    let mut in_title = false;
    let mut in_pre = false;
    let mut in_heading: Option<usize> = None;
    let mut in_li = false;
    let mut in_blockquote = false;
    let mut in_link_href: Option<String> = None;
    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut in_cell = false;
    let mut buf = String::new();

    let flush_buf = |buf: &mut String,
                     nodes: &mut Vec<HtmlNode>,
                     in_heading: Option<usize>,
                     in_li: bool,
                     in_blockquote: bool,
                     in_pre: bool| {
        let content = if in_pre {
            decode_html_entities(buf)
        } else {
            collapse_ws(&decode_html_entities(buf))
        };
        buf.clear();
        if content.is_empty() {
            return;
        }
        if in_pre {
            nodes.push(HtmlNode::CodeBlock(content));
        } else if let Some(lvl) = in_heading {
            nodes.push(HtmlNode::Heading(lvl, content));
        } else if in_li {
            nodes.push(HtmlNode::ListItem(content));
        } else if in_blockquote {
            nodes.push(HtmlNode::BlockQuote(content));
        } else {
            nodes.push(HtmlNode::Paragraph(content));
        }
    };

    while i < len {
        if bytes[i] == b'<' {
            // Comment <!-- ... -->
            if html[i..].starts_with("<!--") {
                if let Some(end) = html[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                    continue;
                } else {
                    break;
                }
            }

            let Some(close_rel) = html[i..].find('>') else {
                break;
            };
            let tag_raw = &html[i + 1..i + close_rel];
            i += close_rel + 1;

            let trimmed = tag_raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
                continue;
            }

            let is_closing = trimmed.starts_with('/');
            let inner = trimmed.trim_start_matches('/').trim_end_matches('/').trim();
            let tag_name = inner
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            if let Some(ref skipping) = skip_tag {
                if is_closing && tag_name == *skipping {
                    skip_tag = None;
                }
                continue;
            }

            if !is_closing {
                match tag_name.as_str() {
                    "script" => {
                        has_scripts = true;
                        skip_tag = Some("script".into());
                    }
                    "style" | "noscript" | "template" | "svg" => {
                        if tag_name == "svg" {
                            has_scripts = true;
                        }
                        skip_tag = Some(tag_name);
                    }
                    "canvas" => {
                        has_scripts = true;
                    }
                    "title" => {
                        in_title = true;
                        buf.clear();
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        let lvl = tag_name[1..].parse::<usize>().unwrap_or(2);
                        in_heading = Some(lvl);
                    }
                    "p" | "div" | "section" | "article" | "header" | "footer" | "main" => {
                        if !in_table {
                            flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        }
                    }
                    "br" => {
                        buf.push('\n');
                    }
                    "hr" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        nodes.push(HtmlNode::Hr);
                    }
                    "li" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_li = true;
                    }
                    "blockquote" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_blockquote = true;
                    }
                    "pre" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_pre = true;
                    }
                    "img" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        let src = extract_attr(inner, "src").unwrap_or_default();
                        let alt = extract_attr(inner, "alt").unwrap_or_default();
                        if !src.is_empty() {
                            nodes.push(HtmlNode::Image { src, alt });
                        }
                    }
                    "a" => {
                        if !in_table {
                            if let Some(href) = extract_attr(inner, "href") {
                                if !href.starts_with('#') && !href.starts_with("javascript:") {
                                    flush_buf(
                                        &mut buf,
                                        &mut nodes,
                                        in_heading,
                                        in_li,
                                        in_blockquote,
                                        in_pre,
                                    );
                                    in_link_href = Some(href);
                                }
                            }
                        }
                    }
                    "table" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_table = true;
                        table_rows.clear();
                    }
                    "tr" => {
                        current_row.clear();
                    }
                    "td" | "th" => {
                        in_cell = true;
                        buf.clear();
                    }
                    _ => {}
                }
            } else {
                match tag_name.as_str() {
                    "title" => {
                        title = collapse_ws(&decode_html_entities(&buf));
                        buf.clear();
                        in_title = false;
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_heading = None;
                    }
                    "p" | "div" | "section" | "article" => {
                        if !in_table {
                            flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        }
                    }
                    "li" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_li = false;
                    }
                    "blockquote" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_blockquote = false;
                    }
                    "pre" => {
                        flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
                        in_pre = false;
                    }
                    "a" => {
                        if let Some(href) = in_link_href.take() {
                            let label = collapse_ws(&decode_html_entities(&buf));
                            buf.clear();
                            nodes.push(HtmlNode::Link { href, label });
                        }
                    }
                    "td" | "th" => {
                        if in_cell {
                            current_row.push(collapse_ws(&decode_html_entities(&buf)));
                            buf.clear();
                            in_cell = false;
                        }
                    }
                    "tr" => {
                        if !current_row.is_empty() {
                            table_rows.push(std::mem::take(&mut current_row));
                        }
                    }
                    "table" => {
                        if !table_rows.is_empty() {
                            nodes.push(HtmlNode::Table(std::mem::take(&mut table_rows)));
                        }
                        in_table = false;
                    }
                    _ => {}
                }
            }
        } else {
            let start = i;
            while i < len && bytes[i] != b'<' {
                i += 1;
            }
            if skip_tag.is_none() {
                if let Some(chunk) = html.get(start..i) {
                    if in_title || in_cell || in_link_href.is_some() || in_pre || !chunk.trim().is_empty() {
                        buf.push_str(chunk);
                    }
                }
            }
        }
    }

    flush_buf(&mut buf, &mut nodes, in_heading, in_li, in_blockquote, in_pre);
    (title, has_scripts, nodes)
}

pub fn extract_attr(tag_inner: &str, attr_name: &str) -> Option<String> {
    let lower = tag_inner.to_ascii_lowercase();
    let pattern = format!("{}=", attr_name);
    let idx = lower.find(&pattern)?;
    let rest = tag_inner[idx + pattern.len()..].trim_start();
    if let Some(s) = rest.strip_prefix('"') {
        s.split('"').next().map(|v| v.to_string())
    } else if let Some(s) = rest.strip_prefix('\'') {
        s.split('\'').next().map(|v| v.to_string())
    } else {
        rest.split_whitespace().next().map(|v| v.to_string())
    }
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn open_in_system_browser(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &path.display().to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

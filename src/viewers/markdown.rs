use crate::image_cache::{measure_github_image, render_github_image, resolve_local_path, ImageCache};
use crate::theme::Palette;
use crate::viewers::html::extract_attr;
use crate::viewers::text_common::{build_highlighted_line, TextViewOptions};
use crate::viewers::ViewerAction;
use eframe::egui::{self, CornerRadius, FontId, Margin, ScrollArea, Sense, Stroke, TextFormat, Ui};
use egui::text::LayoutJob;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::path::Path;

/// Render Markdown (`.md`, `.markdown`) and MDX (`.mdx`) using `pulldown-cmark`,
/// including local relative images, inline `<img src="...">`, and clickable local file links.
pub fn render_markdown(
    ui: &mut Ui,
    source: &str,
    is_mdx: bool,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    opts: &TextViewOptions,
    p: &Palette,
) -> ViewerAction {
    let mut action = ViewerAction::default();

    let viewport_w = (ui.available_width() - 56.0).max(160.0);
    let scroll = if opts.wrap {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .drag_to_scroll(false)
    } else {
        ScrollArea::both()
            .auto_shrink([false, false])
            .drag_to_scroll(false)
    };
    scroll.show(ui, |ui| {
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
                        ui.set_max_width(viewport_w.min(880.0));
                    }

                    let mut md_opts = Options::empty();
                    md_opts.insert(Options::ENABLE_TABLES);
                    md_opts.insert(Options::ENABLE_STRIKETHROUGH);
                    md_opts.insert(Options::ENABLE_TASKLISTS);
                    md_opts.insert(Options::ENABLE_FOOTNOTES);

                    let parser = Parser::new_ext(source, md_opts);

                    let mut in_heading: Option<HeadingLevel> = None;
                    let mut in_code_block = false;
                    let mut code_lang = String::new();
                    let mut code_buf = String::new();
                    let mut in_blockquote = false;
                    let mut list_stack: Vec<Option<u64>> = Vec::new();
                    let mut in_table = false;
                    let mut table_rows: Vec<Vec<String>> = Vec::new();
                    let mut current_row: Vec<String> = Vec::new();
                    let mut current_cell = String::new();
                    let mut in_table_cell = false;

                    let mut in_image_src: Option<String> = None;
                    let mut image_alt = String::new();

                    let mut bold = false;
                    let mut italic = false;
                    let mut strike = false;
                    let mut current_link: Option<String> = None;
                    let mut local_links_in_block: Vec<String> = Vec::new();
                    let mut current_job = LayoutJob::default();
                    let mut pending_task: Option<bool> = None;
                    let mut align_center_depth: usize = 0;
                    let mut html_link_href: Option<String> = None;
                    let mut in_kbd = false;
                    let mut pending_img_row: Vec<HtmlImgItem> = Vec::new();

                    let flush_job = |ui: &mut Ui,
                                     job: &mut LayoutJob,
                                     blockquote: bool,
                                     heading: Option<HeadingLevel>,
                                     centered: bool,
                                     task: &mut Option<bool>,
                                     local_links: &mut Vec<String>,
                                     action: &mut ViewerAction| {
                        if job.is_empty() && task.is_none() {
                            return;
                        }
                        let mut taken = std::mem::take(job);
                        if opts.wrap {
                            taken.wrap.max_width = ui.available_width().max(120.0);
                            taken.wrap.break_anywhere = true;
                        } else {
                            taken.wrap.max_width = f32::INFINITY;
                        }
                        if centered && !blockquote && task.is_none() {
                            taken.halign = egui::Align::Center;
                        }
                        if blockquote {
                            let trim_t = taken.text.trim_start();
                            let alert_bar = if trim_t.starts_with("[!NOTE]") {
                                egui::Color32::from_rgb(47, 129, 247)
                            } else if trim_t.starts_with("[!TIP]") {
                                egui::Color32::from_rgb(63, 185, 80)
                            } else if trim_t.starts_with("[!IMPORTANT]") {
                                egui::Color32::from_rgb(163, 113, 247)
                            } else if trim_t.starts_with("[!WARNING]") {
                                egui::Color32::from_rgb(210, 153, 34)
                            } else if trim_t.starts_with("[!CAUTION]") {
                                egui::Color32::from_rgb(248, 81, 73)
                            } else {
                                p.accent
                            };
                            egui::Frame::new()
                                .fill(p.bg_surface)
                                .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (bar, _) = ui.allocate_exact_size(
                                            egui::vec2(3.5, 22.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().rect_filled(bar, CornerRadius::same(2), alert_bar);
                                        ui.add_space(6.0);
                                        ui.label(taken);
                                    });
                                });
                            ui.add_space(6.0);
                        } else if let Some(checked) = task.take() {
                            ui.horizontal_top(|ui| {
                                let icon = if checked { "[x]" } else { "[ ]" };
                                let col = if checked { p.accent_text } else { p.text_muted };
                                ui.label(egui::RichText::new(icon).monospace().color(col).strong());
                                ui.label(taken);
                            });
                            ui.add_space(3.0);
                        } else {
                            if centered {
                                ui.vertical_centered(|ui| {
                                    ui.label(taken);
                                });
                            } else {
                                ui.label(taken);
                            }
                            if matches!(heading, Some(HeadingLevel::H1) | Some(HeadingLevel::H2)) {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 1.5),
                                    Sense::hover(),
                                );
                                let color = p.border_subtle;
                                ui.painter().rect_filled(rect, CornerRadius::same(1), color);
                                ui.add_space(8.0);
                            } else {
                                ui.add_space(6.0);
                            }
                        }

                        // Render clickable pills for any linked local files in this paragraph
                        if !local_links.is_empty() {
                            let links = std::mem::take(local_links);
                            ui.horizontal_wrapped(|ui| {
                                for href in links {
                                    let resolved = resolve_local_path(base_dir, &href);
                                    if resolved.exists() {
                                        let btn = egui::Button::new(
                                            egui::RichText::new(format!("OPEN -> {}", href))
                                                .monospace()
                                                .size(10.5)
                                                .color(p.accent_text),
                                        )
                                        .fill(p.bg_surface)
                                        .stroke(Stroke::new(1.0_f32, p.border_strong))
                                        .corner_radius(CornerRadius::same(12));
                                        if ui
                                            .add(btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            action.open_file = Some(resolved);
                                        }
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                    };

                    for event in parser {
                        match event {
                            Event::Start(tag) => match tag {
                                Tag::Heading { level, .. } => {
                                    if !pending_img_row.is_empty() {
                                        render_html_img_row(ui, &mut pending_img_row, align_center_depth > 0, base_dir, image_cache, &mut action, p);
                                    }
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    ui.add_space(10.0);
                                    in_heading = Some(level);
                                }
                                Tag::Paragraph => {}
                                Tag::BlockQuote(_) => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    in_blockquote = true;
                                }
                                Tag::CodeBlock(kind) => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    in_code_block = true;
                                    code_buf.clear();
                                    code_lang = match kind {
                                        CodeBlockKind::Fenced(lang) => lang.to_string(),
                                        CodeBlockKind::Indented => "text".to_string(),
                                    };
                                }
                                Tag::List(start) => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    list_stack.push(start);
                                }
                                Tag::Item => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                                    let bullet = if let Some(slot) = list_stack.last_mut() {
                                        if let Some(num) = slot {
                                            let s = format!("{}{}. ", indent, *num);
                                            *num += 1;
                                            s
                                        } else {
                                            format!("{}• ", indent)
                                        }
                                    } else {
                                        "• ".to_string()
                                    };
                                    current_job.append(
                                        &bullet,
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::proportional(opts.font_size),
                                            color: p.accent_text,
                                            ..Default::default()
                                        },
                                    );
                                }
                                Tag::Image { dest_url, .. } => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    in_image_src = Some(dest_url.to_string());
                                    image_alt.clear();
                                }
                                Tag::Strong => bold = true,
                                Tag::Emphasis => italic = true,
                                Tag::Strikethrough => strike = true,
                                Tag::Link { dest_url, .. } => {
                                    let url = dest_url.to_string();
                                    if !url.starts_with("http://")
                                        && !url.starts_with("https://")
                                        && !url.starts_with('#')
                                        && !url.starts_with("mailto:")
                                    {
                                        local_links_in_block.push(url.clone());
                                    }
                                    current_link = Some(url);
                                }
                                Tag::Table(_) => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    in_table = true;
                                    table_rows.clear();
                                }
                                Tag::TableHead | Tag::TableRow => {
                                    current_row.clear();
                                }
                                Tag::TableCell => {
                                    in_table_cell = true;
                                    current_cell.clear();
                                }
                                _ => {}
                            },
                            Event::End(tag_end) => match tag_end {
                                TagEnd::Heading(_) => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    in_heading = None;
                                }
                                TagEnd::Paragraph => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                }
                                TagEnd::BlockQuote(_) => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    in_blockquote = false;
                                }
                                TagEnd::CodeBlock => {
                                    render_code_card(ui, &code_buf, &code_lang, opts, p);
                                    in_code_block = false;
                                }
                                TagEnd::List(_) => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    list_stack.pop();
                                    ui.add_space(4.0);
                                }
                                TagEnd::Item => {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                }
                                TagEnd::Image => {
                                    if let Some(src) = in_image_src.take() {
                                        let href = current_link.as_deref();
                                        let max_w = ui.available_width().min(820.0);
                                        if align_center_depth > 0 {
                                            ui.vertical_centered(|ui| {
                                                if let Some(path) = render_github_image(
                                                    ui,
                                                    image_cache,
                                                    base_dir,
                                                    &src,
                                                    &image_alt,
                                                    None,
                                                    None,
                                                    href,
                                                    max_w,
                                                    p,
                                                ) {
                                                    action.open_file = Some(path);
                                                }
                                            });
                                        } else if let Some(path) = render_github_image(
                                            ui,
                                            image_cache,
                                            base_dir,
                                            &src,
                                            &image_alt,
                                            None,
                                            None,
                                            href,
                                            max_w,
                                            p,
                                        ) {
                                            action.open_file = Some(path);
                                        }
                                        ui.add_space(6.0);
                                    }
                                    image_alt.clear();
                                }
                                TagEnd::Strong => bold = false,
                                TagEnd::Emphasis => italic = false,
                                TagEnd::Strikethrough => strike = false,
                                TagEnd::Link => {
                                    if let Some(url) = current_link.take() {
                                        current_job.append(
                                            &format!(" ({})", url),
                                            0.0,
                                            TextFormat {
                                                font_id: FontId::proportional(opts.font_size * 0.85),
                                                color: p.text_muted,
                                                ..Default::default()
                                            },
                                        );
                                    }
                                }
                                TagEnd::TableCell => {
                                    in_table_cell = false;
                                    current_row.push(std::mem::take(&mut current_cell));
                                }
                                TagEnd::TableHead | TagEnd::TableRow => {
                                    if !current_row.is_empty() {
                                        table_rows.push(std::mem::take(&mut current_row));
                                    }
                                }
                                TagEnd::Table => {
                                    render_table(ui, &table_rows, opts, p);
                                    table_rows.clear();
                                    in_table = false;
                                }
                                _ => {}
                            },
                            Event::Text(text) => {
                                if in_image_src.is_some() {
                                    image_alt.push_str(&text);
                                } else if in_code_block {
                                    code_buf.push_str(&text);
                                } else if in_table_cell {
                                    current_cell.push_str(&text);
                                } else if is_mdx
                                    && (text.trim_start().starts_with("import ")
                                        || text.trim_start().starts_with("export "))
                                {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    render_mdx_directive(ui, &text, opts, p);
                                } else {
                                    let size = heading_size(in_heading, opts.font_size);
                                    let color = if current_link.is_some() {
                                        p.accent_text
                                    } else if bold && in_heading.is_none() {
                                        p.text_primary
                                    } else {
                                        p.text_primary
                                    };
                                    let mut fmt = if in_kbd {
                                        TextFormat {
                                            font_id: FontId::monospace(opts.font_size * 0.88),
                                            color: p.text_primary,
                                            background: p.bg_surface_alt,
                                            ..Default::default()
                                        }
                                    } else {
                                        TextFormat {
                                            font_id: FontId::proportional(size),
                                            color,
                                            italics: italic,
                                            ..Default::default()
                                        }
                                    };
                                    if strike {
                                        fmt.strikethrough = Stroke::new(1.2_f32, p.text_muted);
                                    }
                                    if current_link.is_some() {
                                        fmt.underline = Stroke::new(1.0_f32, p.accent_text);
                                    }
                                    if !opts.search_query.is_empty()
                                        && text
                                            .to_lowercase()
                                            .contains(&opts.search_query.to_lowercase())
                                    {
                                        fmt.background = p.accent.gamma_multiply(0.25);
                                    }
                                    current_job.append(&text, 0.0, fmt);
                                }
                            }
                            Event::Code(code) => {
                                if in_table_cell {
                                    current_cell.push_str(&code);
                                } else {
                                    current_job.append(
                                        &format!(" {} ", code),
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::monospace(opts.font_size * 0.92),
                                            color: p.accent_text,
                                            background: p.bg_surface_alt,
                                            ..Default::default()
                                        },
                                    );
                                }
                            }
                            Event::Html(html) | Event::InlineHtml(html) => {
                                let trimmed = html.trim();
                                if trimmed.is_empty() || trimmed.starts_with("<!--") {
                                    continue;
                                }
                                let lower = trimmed.to_ascii_lowercase();

                                // Multi-tag HTML block (e.g. GitHub `<div align="center"> ... <a href><img ...></a> ... </div>`)
                                let is_block_html = lower.contains("<div")
                                    || lower.contains("</div>")
                                    || lower.contains("<p ")
                                    || lower.contains("<p>")
                                    || lower.contains("</p>")
                                    || lower.contains("<center")
                                    || lower.contains("</center>")
                                    || lower.contains("<img")
                                    || lower.contains("<hr");

                                if is_block_html {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    process_github_html_chunk(
                                        ui,
                                        trimmed,
                                        base_dir,
                                        image_cache,
                                        &mut align_center_depth,
                                        &mut html_link_href,
                                        &mut pending_img_row,
                                        &mut action,
                                        opts,
                                        p,
                                    );
                                    continue;
                                }

                                // Inline HTML tags commonly used in GitHub READMEs
                                if lower.starts_with("<br") {
                                    if !pending_img_row.is_empty() {
                                        render_html_img_row(
                                            ui,
                                            &mut pending_img_row,
                                            align_center_depth > 0,
                                            base_dir,
                                            image_cache,
                                            &mut action,
                                            p,
                                        );
                                    } else {
                                        current_job.append(
                                            "
",
                                            0.0,
                                            TextFormat {
                                                font_id: FontId::proportional(opts.font_size),
                                                color: p.text_primary,
                                                ..Default::default()
                                            },
                                        );
                                    }
                                } else if lower.starts_with("<a ") {
                                    html_link_href = extract_attr(trimmed, "href");
                                    current_link = html_link_href.clone();
                                } else if lower == "</a>" {
                                    html_link_href = None;
                                    current_link = None;
                                } else if lower == "<b>" || lower == "<strong>" {
                                    bold = true;
                                } else if lower == "</b>" || lower == "</strong>" {
                                    bold = false;
                                } else if lower == "<i>" || lower == "<em>" {
                                    italic = true;
                                } else if lower == "</i>" || lower == "</em>" {
                                    italic = false;
                                } else if lower == "<kbd>" {
                                    in_kbd = true;
                                } else if lower == "</kbd>" {
                                    in_kbd = false;
                                } else if lower.starts_with("<details")
                                    || lower == "</details>"
                                    || lower.starts_with("<summary")
                                    || lower == "</summary>"
                                    || lower.starts_with("<picture")
                                    || lower == "</picture>"
                                    || lower.starts_with("<source")
                                    || lower.starts_with("<span")
                                    || lower == "</span>"
                                    || lower == "<sub>"
                                    || lower == "</sub>"
                                    || lower == "<sup>"
                                    || lower == "</sup>"
                                {
                                    // Silently honor semantic wrapper tags without printing raw HTML
                                } else if is_mdx {
                                    flush_job(
                                        ui,
                                        &mut current_job,
                                        in_blockquote,
                                        in_heading,
                                        align_center_depth > 0,
                                        &mut pending_task,
                                        &mut local_links_in_block,
                                        &mut action,
                                    );
                                    render_mdx_directive(ui, trimmed, opts, p);
                                }
                            }
                            Event::SoftBreak => {
                                if !in_code_block && !in_table_cell && in_image_src.is_none() {
                                    current_job.append(
                                        " ",
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::proportional(opts.font_size),
                                            color: p.text_primary,
                                            ..Default::default()
                                        },
                                    );
                                }
                            }
                            Event::HardBreak => {
                                if !in_code_block && !in_table_cell && in_image_src.is_none() {
                                    current_job.append(
                                        "\n",
                                        0.0,
                                        TextFormat {
                                            font_id: FontId::proportional(opts.font_size),
                                            color: p.text_primary,
                                            ..Default::default()
                                        },
                                    );
                                }
                            }
                            Event::Rule => {
                                if !pending_img_row.is_empty() {
                                    render_html_img_row(ui, &mut pending_img_row, align_center_depth > 0, base_dir, image_cache, &mut action, p);
                                }
                                flush_job(
                                    ui,
                                    &mut current_job,
                                    in_blockquote,
                                    in_heading,
                                    align_center_depth > 0,
                                    &mut pending_task,
                                    &mut local_links_in_block,
                                    &mut action,
                                );
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(6.0);
                            }
                            Event::TaskListMarker(checked) => {
                                current_job = LayoutJob::default();
                                pending_task = Some(checked);
                            }
                            _ => {}
                        }
                    }
                    if !pending_img_row.is_empty() {
                        render_html_img_row(
                            ui,
                            &mut pending_img_row,
                            align_center_depth > 0,
                            base_dir,
                            image_cache,
                            &mut action,
                            p,
                        );
                    }
                    flush_job(
                        ui,
                        &mut current_job,
                        in_blockquote,
                        in_heading,
                        align_center_depth > 0,
                        &mut pending_task,
                        &mut local_links_in_block,
                        &mut action,
                    );
                });
        });

    action
}

fn heading_size(level: Option<HeadingLevel>, base: f32) -> f32 {
    match level {
        Some(HeadingLevel::H1) => base * 1.9,
        Some(HeadingLevel::H2) => base * 1.5,
        Some(HeadingLevel::H3) => base * 1.25,
        Some(HeadingLevel::H4) => base * 1.12,
        Some(HeadingLevel::H5) | Some(HeadingLevel::H6) => base * 1.05,
        None => base,
    }
}

pub fn render_code_card(
    ui: &mut Ui,
    code: &str,
    lang: &str,
    opts: &TextViewOptions,
    p: &Palette,
) {
    egui::Frame::new()
        .fill(p.code_bg)
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if !lang.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(lang.to_uppercase())
                            .monospace()
                            .size(10.5)
                            .color(p.accent_text)
                            .strong(),
                    );
                });
                ui.add_space(4.0);
            }
            let card_w = ui.available_width().max(100.0);
            if opts.wrap {
                for line in code.lines() {
                    let mut job = build_highlighted_line(
                        line,
                        lang,
                        opts.font_size * 0.92,
                        &opts.search_query,
                        p,
                        true,
                        true,
                    );
                    job.wrap.max_width = card_w;
                    job.wrap.break_anywhere = true;
                    ui.label(job);
                }
            } else {
                ScrollArea::horizontal()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for line in code.lines() {
                            let mut job = build_highlighted_line(
                                line,
                                lang,
                                opts.font_size * 0.92,
                                &opts.search_query,
                                p,
                                true,
                                false,
                            );
                            job.wrap.max_width = f32::INFINITY;
                            ui.label(job);
                        }
                    });
            }
        });
    ui.add_space(8.0);
}

fn render_mdx_directive(ui: &mut Ui, text: &str, opts: &TextViewOptions, p: &Palette) {
    if text.is_empty() {
        return;
    }
    egui::Frame::new()
        .fill(p.bg_surface_alt)
        .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("JSX")
                        .monospace()
                        .size(10.0)
                        .color(p.on_accent)
                        .background_color(p.accent),
                );
                ui.label(
                    egui::RichText::new(text)
                        .monospace()
                        .size(opts.font_size * 0.88)
                        .color(p.syntax_type),
                );
            });
        });
    ui.add_space(4.0);
}

pub fn render_table(ui: &mut Ui, rows: &[Vec<String>], opts: &TextViewOptions, p: &Palette) {
    if rows.is_empty() {
        return;
    }
    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            let col_count = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
            let col_w = ((ui.available_width() - 28.0) / col_count as f32).clamp(72.0, 280.0);
            let render_grid = |ui: &mut Ui| {
                egui::Grid::new(ui.next_auto_id())
                    .striped(true)
                    .spacing([14.0, 8.0])
                    .max_col_width(if opts.wrap { col_w } else { f32::INFINITY })
                    .show(ui, |ui| {
                        for (r_idx, row) in rows.iter().enumerate() {
                            for cell in row {
                                let rt = if r_idx == 0 {
                                    egui::RichText::new(cell)
                                        .size(opts.font_size * 0.95)
                                        .color(p.accent_text)
                                        .strong()
                                } else {
                                    egui::RichText::new(cell)
                                        .size(opts.font_size * 0.95)
                                        .color(p.text_primary)
                                };
                                let lbl = if opts.wrap {
                                    egui::Label::new(rt).wrap()
                                } else {
                                    egui::Label::new(rt).extend()
                                };
                                ui.add(lbl);
                            }
                            ui.end_row();
                        }
                    });
            };
            if opts.wrap {
                render_grid(ui);
            } else {
                ScrollArea::horizontal()
                    .auto_shrink([false, true])
                    .show(ui, render_grid);
            }
        });
    ui.add_space(10.0);
}


#[derive(Clone)]
struct HtmlImgItem {
    src: String,
    alt: String,
    width: Option<f32>,
    height: Option<f32>,
    href: Option<String>,
}

fn parse_html_px_attr(tag: &str, name: &str) -> Option<f32> {
    let raw = extract_attr(tag, name)?;
    let cleaned = raw.trim().trim_end_matches("px").trim();
    if cleaned.ends_with('%') {
        return None;
    }
    cleaned.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

fn render_html_img_row(
    ui: &mut Ui,
    row: &mut Vec<HtmlImgItem>,
    centered: bool,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    action: &mut ViewerAction,
    p: &Palette,
) {
    if row.is_empty() {
        return;
    }
    let items = std::mem::take(row);
    let avail_w = ui.available_width().max(120.0);
    let gap = 10.0f32;
    let ctx = ui.ctx().clone();

    // Measure each item so we can wrap cleanly into centered sub-rows just like GitHub!
    let mut measured: Vec<(HtmlImgItem, f32)> = Vec::with_capacity(items.len());
    for item in items {
        let w = measure_github_image(
            &ctx,
            image_cache,
            base_dir,
            &item.src,
            item.width,
            item.height,
            avail_w,
        )
        .map(|s| s.x)
        .unwrap_or(item.width.unwrap_or(140.0));
        measured.push((item, w));
    }

    // Partition into visual lines that fit within avail_w
    let mut lines: Vec<Vec<(HtmlImgItem, f32)>> = Vec::new();
    let mut cur_line: Vec<(HtmlImgItem, f32)> = Vec::new();
    let mut cur_w = 0.0f32;
    for (item, w) in measured {
        let add_w = if cur_line.is_empty() { w } else { gap + w };
        if !cur_line.is_empty() && cur_w + add_w > avail_w {
            lines.push(std::mem::take(&mut cur_line));
            cur_w = w;
            cur_line.push((item, w));
        } else {
            cur_w += add_w;
            cur_line.push((item, w));
        }
    }
    if !cur_line.is_empty() {
        lines.push(cur_line);
    }

    for line in lines {
        let total_w: f32 = line.iter().map(|(_, w)| *w).sum::<f32>()
            + gap * (line.len().saturating_sub(1) as f32);
        let pad_left = if centered && total_w < avail_w {
            (avail_w - total_w) * 0.5
        } else {
            0.0
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if pad_left > 1.0 {
                ui.add_space(pad_left);
            }
            for (item, _) in &line {
                if let Some(path) = render_github_image(
                    ui,
                    image_cache,
                    base_dir,
                    &item.src,
                    &item.alt,
                    item.width,
                    item.height,
                    item.href.as_deref(),
                    avail_w,
                    p,
                ) {
                    action.open_file = Some(path);
                }
            }
        });
        ui.add_space(8.0);
    }
}

/// Parse and render a GitHub-flavored HTML block (supporting `<div align="center">`, `<p align="center">`,
/// inline `<a href><img src width height alt></a>` rows, `<br>`, `<hr>`, and centered text).
#[allow(clippy::too_many_arguments)]
fn process_github_html_chunk(
    ui: &mut Ui,
    chunk: &str,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    align_center_depth: &mut usize,
    html_link_href: &mut Option<String>,
    pending_img_row: &mut Vec<HtmlImgItem>,
    action: &mut ViewerAction,
    opts: &TextViewOptions,
    p: &Palette,
) {
    let mut rest = chunk;
    while !rest.is_empty() {
        if let Some(lt) = rest.find('<') {
            let text_before = &rest[..lt];
            let trimmed_text = text_before.trim();
            if !trimmed_text.is_empty() {
                render_html_img_row(
                    ui,
                    pending_img_row,
                    *align_center_depth > 0,
                    base_dir,
                    image_cache,
                    action,
                    p,
                );
                let rt = egui::RichText::new(trimmed_text)
                    .size(opts.font_size)
                    .color(p.text_primary);
                if *align_center_depth > 0 {
                    ui.vertical_centered(|ui| {
                        ui.label(rt);
                    });
                } else {
                    ui.label(rt);
                }
                ui.add_space(4.0);
            }
            let after_lt = &rest[lt..];
            let Some(gt) = after_lt.find('>') else {
                break;
            };
            let tag = &after_lt[..=gt];
            let tag_low = tag.to_ascii_lowercase();
            rest = &after_lt[gt + 1..];

            if tag_low.starts_with("<!--") {
                continue;
            } else if tag_low.starts_with("<div") || tag_low.starts_with("<p ") || tag_low == "<p>" || tag_low.starts_with("<center") {
                render_html_img_row(
                    ui,
                    pending_img_row,
                    *align_center_depth > 0,
                    base_dir,
                    image_cache,
                    action,
                    p,
                );
                let is_center = tag_low.starts_with("<center")
                    || extract_attr(tag, "align")
                        .map(|a| a.eq_ignore_ascii_case("center"))
                        .unwrap_or(false);
                if is_center {
                    *align_center_depth += 1;
                }
            } else if tag_low.starts_with("</div") || tag_low.starts_with("</p") || tag_low.starts_with("</center") {
                render_html_img_row(
                    ui,
                    pending_img_row,
                    *align_center_depth > 0,
                    base_dir,
                    image_cache,
                    action,
                    p,
                );
                *align_center_depth = align_center_depth.saturating_sub(1);
            } else if tag_low.starts_with("<br") {
                render_html_img_row(
                    ui,
                    pending_img_row,
                    *align_center_depth > 0,
                    base_dir,
                    image_cache,
                    action,
                    p,
                );
            } else if tag_low.starts_with("<hr") {
                render_html_img_row(
                    ui,
                    pending_img_row,
                    *align_center_depth > 0,
                    base_dir,
                    image_cache,
                    action,
                    p,
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
            } else if tag_low.starts_with("<a ") {
                *html_link_href = extract_attr(tag, "href");
            } else if tag_low.starts_with("</a") {
                *html_link_href = None;
            } else if tag_low.starts_with("<img") {
                if let Some(src) = extract_attr(tag, "src") {
                    let alt = extract_attr(tag, "alt").unwrap_or_default();
                    let width = parse_html_px_attr(tag, "width");
                    let height = parse_html_px_attr(tag, "height");
                    pending_img_row.push(HtmlImgItem {
                        src,
                        alt,
                        width,
                        height,
                        href: html_link_href.clone(),
                    });
                }
            }
        } else {
            let trimmed_text = rest.trim();
            if !trimmed_text.is_empty() {
                render_html_img_row(
                    ui,
                    pending_img_row,
                    *align_center_depth > 0,
                    base_dir,
                    image_cache,
                    action,
                    p,
                );
                let rt = egui::RichText::new(trimmed_text)
                    .size(opts.font_size)
                    .color(p.text_primary);
                if *align_center_depth > 0 {
                    ui.vertical_centered(|ui| {
                        ui.label(rt);
                    });
                } else {
                    ui.label(rt);
                }
                ui.add_space(4.0);
            }
            break;
        }
    }
    // Keep pending_img_row open while inside a centered block so adjacent `<a href><img ...></a>` lines sit side-by-side!
    if *align_center_depth == 0 {
        render_html_img_row(
            ui,
            pending_img_row,
            false,
            base_dir,
            image_cache,
            action,
            p,
        );
    }
}

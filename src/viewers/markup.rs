use crate::detector::TextKind;
use crate::image_cache::{render_embedded_image, ImageCache};
use crate::theme::Palette;
use crate::viewers::markdown::{render_code_card, render_table};
use crate::viewers::text_common::TextViewOptions;
use eframe::egui::{self, CornerRadius, Margin, ScrollArea, Stroke, Ui};
use std::path::Path;

/// Rich renderers for `.rst`, `.adoc`/`.asciidoc`, `.org`, `.wiki`, `.tex`/`.latex`, and `.typ`.
pub fn render_markup(
    ui: &mut Ui,
    source: &str,
    kind: TextKind,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    opts: &TextViewOptions,
    p: &Palette,
) {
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
                    if opts.wrap { ui.set_max_width(880.0); }
                    match kind {
                        TextKind::Rst => render_rst(ui, source, base_dir, image_cache, opts, p),
                        TextKind::AsciiDoc => {
                            render_asciidoc(ui, source, base_dir, image_cache, opts, p)
                        }
                        TextKind::OrgMode => render_org(ui, source, base_dir, image_cache, opts, p),
                        TextKind::Wiki => render_wiki(ui, source, opts, p),
                        TextKind::Latex => render_latex(ui, source, opts, p),
                        TextKind::Typst => render_typst(ui, source, opts, p),
                        _ => {}
                    }
                });
        });
}

fn render_heading(ui: &mut Ui, text: &str, level: usize, opts: &TextViewOptions, p: &Palette) {
    ui.add_space(if level <= 2 { 10.0 } else { 6.0 });
    let mult = match level {
        1 => 1.85,
        2 => 1.45,
        3 => 1.22,
        _ => 1.08,
    };
    ui.label(
        egui::RichText::new(text)
            .size(opts.font_size * mult)
            .color(p.text_primary)
            .strong(),
    );
    if level <= 2 {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 2.0),
            egui::Sense::hover(),
        );
        let col = if level == 1 { p.accent } else { p.border_strong };
        ui.painter().rect_filled(rect, CornerRadius::same(1), col);
    }
    ui.add_space(6.0);
}

fn render_callout(ui: &mut Ui, tag: &str, body: &str, opts: &TextViewOptions, p: &Palette) {
    let badge_col = match tag.to_uppercase().as_str() {
        "WARNING" | "CAUTION" | "IMPORTANT" => p.status_warn,
        "ERROR" | "DANGER" => p.status_error,
        _ => p.accent_text,
    };
    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0_f32, badge_col.gamma_multiply(0.7)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                egui::RichText::new(tag.to_uppercase())
                    .monospace()
                    .size(11.0)
                    .color(badge_col)
                    .strong(),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(body)
                    .size(opts.font_size)
                    .color(p.text_primary),
            );
        });
    ui.add_space(8.0);
}

// ---------------------------------------------------------------------------
// reStructuredText (.rst)
// ---------------------------------------------------------------------------
fn render_rst(
    ui: &mut Ui,
    source: &str,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    opts: &TextViewOptions,
    p: &Palette,
) {
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            ui.add_space(4.0);
            i += 1;
            continue;
        }

        if i + 1 < lines.len() && is_rst_adornment(lines[i + 1].trim(), trimmed.len()) {
            let ch = lines[i + 1].trim().chars().next().unwrap_or('=');
            let level = match ch {
                '=' => 1,
                '-' => 2,
                '~' | '^' => 3,
                _ => 4,
            };
            render_heading(ui, trimmed, level, opts, p);
            i += 2;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix(".. ") {
            if let Some((directive, arg)) = rest.split_once("::") {
                let dir = directive.trim().to_lowercase();
                let arg = arg.trim();
                i += 1;
                let mut block = Vec::new();
                while i < lines.len()
                    && (lines[i].trim().is_empty()
                        || lines[i].starts_with("   ")
                        || lines[i].starts_with('\t'))
                {
                    block.push(lines[i].trim_start());
                    i += 1;
                }
                let body = block.join("\n").trim().to_string();
                if dir == "image" || dir == "figure" {
                    render_embedded_image(ui, image_cache, base_dir, arg, &body, p);
                } else if dir == "code-block" || dir == "sourcecode" {
                    render_code_card(ui, &body, arg, opts, p);
                } else {
                    render_callout(
                        ui,
                        &dir,
                        if body.is_empty() { arg } else { &body },
                        opts,
                        p,
                    );
                }
                continue;
            }
        }

        if trimmed.starts_with(':') {
            if let Some(end_key) = trimmed[1..].find(':') {
                let key = &trimmed[1..1 + end_key];
                let val = trimmed[2 + end_key..].trim();
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{}:", key))
                            .color(p.accent_text)
                            .strong()
                            .size(opts.font_size),
                    );
                    ui.label(
                        egui::RichText::new(val)
                            .color(p.text_primary)
                            .size(opts.font_size),
                    );
                });
                i += 1;
                continue;
            }
        }

        if let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("•").color(p.accent_text).size(opts.font_size));
                ui.label(
                    egui::RichText::new(clean_inline_rst(item))
                        .size(opts.font_size)
                        .color(p.text_primary),
                );
            });
            i += 1;
            continue;
        }

        ui.label(
            egui::RichText::new(clean_inline_rst(trimmed))
                .size(opts.font_size)
                .color(p.text_primary),
        );
        i += 1;
    }
}

fn is_rst_adornment(line: &str, min_len: usize) -> bool {
    if line.len() < 3 || line.len() + 2 < min_len {
        return false;
    }
    let Some(first) = line.chars().next() else {
        return false;
    };
    matches!(first, '=' | '-' | '~' | '^' | '+' | '#' | '*') && line.chars().all(|c| c == first)
}

fn clean_inline_rst(s: &str) -> String {
    s.replace("``", "`").replace("**", "")
}

// ---------------------------------------------------------------------------
// AsciiDoc (.adoc, .asciidoc)
// ---------------------------------------------------------------------------
fn render_asciidoc(
    ui: &mut Ui,
    source: &str,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    opts: &TextViewOptions,
    p: &Palette,
) {
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;
    let mut pending_lang = String::new();

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            ui.add_space(4.0);
            i += 1;
            continue;
        }

        if trimmed.starts_with("//") {
            i += 1;
            continue;
        }

        // AsciiDoc image::path[alt]
        if let Some(rest) = trimmed.strip_prefix("image::") {
            if let Some((src, alt_part)) = rest.split_once('[') {
                let alt = alt_part.trim_end_matches(']');
                render_embedded_image(ui, image_cache, base_dir, src.trim(), alt, p);
                i += 1;
                continue;
            }
        }

        if trimmed.starts_with('=') {
            let level = trimmed.chars().take_while(|&c| c == '=').count();
            if level <= 6 && trimmed.chars().nth(level) == Some(' ') {
                render_heading(ui, trimmed[level..].trim(), level, opts, p);
                i += 1;
                continue;
            }
        }

        if trimmed.starts_with("[source") && trimmed.ends_with(']') {
            pending_lang = trimmed
                .trim_matches(|c| c == '[' || c == ']')
                .split(',')
                .nth(1)
                .unwrap_or("text")
                .trim()
                .to_string();
            i += 1;
            continue;
        }

        if trimmed == "----" {
            i += 1;
            let mut buf = Vec::new();
            while i < lines.len() && lines[i].trim() != "----" {
                buf.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            render_code_card(ui, &buf.join("\n"), &pending_lang, opts, p);
            pending_lang.clear();
            continue;
        }

        if trimmed == "|===" {
            i += 1;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim() != "|===" {
                let row_line = lines[i].trim();
                if !row_line.is_empty() && row_line.starts_with('|') {
                    let cells: Vec<String> = row_line
                        .trim_start_matches('|')
                        .split('|')
                        .map(|c| c.trim().to_string())
                        .collect();
                    rows.push(cells);
                }
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            render_table(ui, &rows, opts, p);
            continue;
        }

        let mut handled_admonition = false;
        for tag in ["NOTE:", "TIP:", "WARNING:", "IMPORTANT:", "CAUTION:"] {
            if let Some(rest) = trimmed.strip_prefix(tag) {
                render_callout(ui, tag.trim_end_matches(':'), rest.trim(), opts, p);
                handled_admonition = true;
                break;
            }
        }
        if handled_admonition {
            i += 1;
            continue;
        }

        if let Some(item) = trimmed.strip_prefix("* ").or_else(|| trimmed.strip_prefix("- ")) {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("•").color(p.accent_text).size(opts.font_size));
                ui.label(
                    egui::RichText::new(item)
                        .color(p.text_primary)
                        .size(opts.font_size),
                );
            });
            i += 1;
            continue;
        }

        ui.label(
            egui::RichText::new(trimmed)
                .size(opts.font_size)
                .color(p.text_primary),
        );
        i += 1;
    }
}

// ---------------------------------------------------------------------------
// Emacs Org-mode (.org)
// ---------------------------------------------------------------------------
fn render_org(
    ui: &mut Ui,
    source: &str,
    base_dir: &Path,
    image_cache: &mut ImageCache,
    opts: &TextViewOptions,
    p: &Palette,
) {
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            ui.add_space(4.0);
            i += 1;
            continue;
        }

        // Org image link [[file:image.png]]
        if trimmed.starts_with("[[file:") && trimmed.ends_with("]]") {
            let inner = &trimmed[7..trimmed.len() - 2];
            let src = inner.split("][").next().unwrap_or(inner);
            render_embedded_image(ui, image_cache, base_dir, src, "", p);
            i += 1;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("#+") {
            let lower = rest.to_lowercase();
            if lower.starts_with("begin_src") {
                let lang = rest.split_whitespace().nth(1).unwrap_or("text");
                i += 1;
                let mut buf = Vec::new();
                while i < lines.len() && !lines[i].trim().to_lowercase().starts_with("#+end_src") {
                    buf.push(lines[i]);
                    i += 1;
                }
                if i < lines.len() {
                    i += 1;
                }
                render_code_card(ui, &buf.join("\n"), lang, opts, p);
                continue;
            }
            if let Some((k, v)) = rest.split_once(':') {
                if k.eq_ignore_ascii_case("TITLE") {
                    render_heading(ui, v.trim(), 1, opts, p);
                } else {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{}:", k.to_uppercase()))
                                .monospace()
                                .size(11.5)
                                .color(p.accent_text),
                        );
                        ui.label(
                            egui::RichText::new(v.trim())
                                .size(opts.font_size * 0.92)
                                .color(p.text_secondary),
                        );
                    });
                }
                i += 1;
                continue;
            }
        }

        if trimmed.starts_with('*') {
            let level = trimmed.chars().take_while(|&c| c == '*').count();
            if trimmed.chars().nth(level) == Some(' ') {
                let rest = trimmed[level..].trim();
                let (todo_badge, after_todo) = if let Some(s) = rest.strip_prefix("TODO ") {
                    (Some(("TODO", p.status_warn)), s)
                } else if let Some(s) = rest.strip_prefix("DONE ") {
                    (Some(("DONE", p.status_ok)), s)
                } else {
                    (None, rest)
                };

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some((badge, col)) = todo_badge {
                        ui.label(
                            egui::RichText::new(format!(" {} ", badge))
                                .monospace()
                                .size(11.0)
                                .color(p.on_accent)
                                .background_color(col)
                                .strong(),
                        );
                    }
                    let size = opts.font_size * match level {
                        1 => 1.5,
                        2 => 1.25,
                        _ => 1.1,
                    };
                    ui.label(
                        egui::RichText::new(after_todo)
                            .size(size)
                            .color(p.text_primary)
                            .strong(),
                    );
                });
                i += 1;
                continue;
            }
        }

        if trimmed.starts_with('|') {
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('|') {
                let row = lines[i].trim();
                if !row.starts_with("|-") {
                    let cells: Vec<String> = row
                        .trim_matches('|')
                        .split('|')
                        .map(|c| c.trim().to_string())
                        .collect();
                    rows.push(cells);
                }
                i += 1;
            }
            render_table(ui, &rows, opts, p);
            continue;
        }

        if let Some(item) = trimmed
            .strip_prefix("- [X] ")
            .or_else(|| trimmed.strip_prefix("- [x] "))
        {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("[x]").monospace().color(p.accent_text).strong());
                ui.label(egui::RichText::new(item).size(opts.font_size).color(p.text_primary));
            });
            i += 1;
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- [ ] ") {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("[ ]").monospace().color(p.text_muted));
                ui.label(egui::RichText::new(item).size(opts.font_size).color(p.text_primary));
            });
            i += 1;
            continue;
        }

        ui.label(
            egui::RichText::new(trimmed)
                .size(opts.font_size)
                .color(p.text_primary),
        );
        i += 1;
    }
}

// ---------------------------------------------------------------------------
// Wiki markup (.wiki)
// ---------------------------------------------------------------------------
fn render_wiki(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            ui.add_space(4.0);
            continue;
        }
        if trimmed.starts_with('=') && trimmed.ends_with('=') {
            let eqs = trimmed.chars().take_while(|&c| c == '=').count();
            let title = trimmed.trim_matches('=').trim();
            render_heading(ui, title, eqs.clamp(1, 5), opts, p);
            continue;
        }
        if let Some(item) = trimmed.strip_prefix('*') {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("•").color(p.accent_text).size(opts.font_size));
                ui.label(
                    egui::RichText::new(clean_wiki_inline(item.trim()))
                        .size(opts.font_size)
                        .color(p.text_primary),
                );
            });
            continue;
        }
        if let Some(item) = trimmed.strip_prefix('#') {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("›").color(p.accent_text).size(opts.font_size));
                ui.label(
                    egui::RichText::new(clean_wiki_inline(item.trim()))
                        .size(opts.font_size)
                        .color(p.text_primary),
                );
            });
            continue;
        }
        ui.label(
            egui::RichText::new(clean_wiki_inline(trimmed))
                .size(opts.font_size)
                .color(p.text_primary),
        );
    }
}

fn clean_wiki_inline(s: &str) -> String {
    s.replace("'''", "")
        .replace("''", "")
        .replace("[[", "")
        .replace("]]", "")
}

// ---------------------------------------------------------------------------
// LaTeX (.tex, .latex)
// ---------------------------------------------------------------------------
fn render_latex(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    let mut in_math = false;
    let mut math_buf = Vec::new();

    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('%') {
            continue;
        }
        if trimmed.starts_with("\\documentclass")
            || trimmed.starts_with("\\usepackage")
            || trimmed == "\\begin{document}"
            || trimmed == "\\end{document}"
            || trimmed == "\\maketitle"
        {
            continue;
        }
        if trimmed == "$$"
            || trimmed.starts_with("\\begin{equation")
            || trimmed.starts_with("\\begin{align")
        {
            if in_math {
                render_math_box(ui, &math_buf.join("\n"), opts, p);
                math_buf.clear();
                in_math = false;
            } else {
                in_math = true;
            }
            continue;
        }
        if trimmed.starts_with("\\end{equation") || trimmed.starts_with("\\end{align") {
            render_math_box(ui, &math_buf.join("\n"), opts, p);
            math_buf.clear();
            in_math = false;
            continue;
        }
        if in_math {
            math_buf.push(trimmed);
            continue;
        }
        if let Some(val) = extract_latex_arg(trimmed, "\\title") {
            render_heading(ui, &val, 1, opts, p);
            continue;
        }
        if let Some(val) = extract_latex_arg(trimmed, "\\author") {
            ui.label(
                egui::RichText::new(format!("Author: {}", val))
                    .color(p.text_secondary)
                    .italics()
                    .size(opts.font_size * 0.95),
            );
            continue;
        }
        if let Some(val) = extract_latex_arg(trimmed, "\\section") {
            render_heading(ui, &val, 2, opts, p);
            continue;
        }
        if let Some(val) = extract_latex_arg(trimmed, "\\subsection") {
            render_heading(ui, &val, 3, opts, p);
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("\\item") {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("•").color(p.accent_text).size(opts.font_size));
                ui.label(
                    egui::RichText::new(clean_latex_inline(item.trim()))
                        .size(opts.font_size)
                        .color(p.text_primary),
                );
            });
            continue;
        }
        if trimmed.starts_with("\\begin{") || trimmed.starts_with("\\end{") {
            continue;
        }
        ui.label(
            egui::RichText::new(clean_latex_inline(trimmed))
                .size(opts.font_size)
                .color(p.text_primary),
        );
        ui.add_space(3.0);
    }
}

fn extract_latex_arg(line: &str, cmd: &str) -> Option<String> {
    let rest = line.strip_prefix(cmd)?;
    let rest = rest.trim_start_matches('*');
    let start = rest.find('{')?;
    let end = rest.rfind('}')?;
    if end > start {
        Some(rest[start + 1..end].to_string())
    } else {
        None
    }
}

fn clean_latex_inline(s: &str) -> String {
    let mut out = s.to_string();
    for cmd in ["\\textbf{", "\\textit{", "\\emph{", "\\texttt{"] {
        while let Some(pos) = out.find(cmd) {
            let after = pos + cmd.len();
            if let Some(close) = out[after..].find('}') {
                let inner = out[after..after + close].to_string();
                out.replace_range(pos..after + close + 1, &inner);
            } else {
                break;
            }
        }
    }
    out
}

fn render_math_box(ui: &mut Ui, expr: &str, opts: &TextViewOptions, p: &Palette) {
    egui::Frame::new()
        .fill(p.code_bg)
        .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                egui::RichText::new("MATH")
                    .monospace()
                    .size(10.0)
                    .color(p.accent_text),
            );
            ui.label(
                egui::RichText::new(expr)
                    .monospace()
                    .size(opts.font_size * 1.02)
                    .color(p.text_primary),
            );
        });
    ui.add_space(6.0);
}

// ---------------------------------------------------------------------------
// Typst (.typ)
// ---------------------------------------------------------------------------
fn render_typst(ui: &mut Ui, source: &str, opts: &TextViewOptions, p: &Palette) {
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            ui.add_space(4.0);
            i += 1;
            continue;
        }
        if trimmed.starts_with("//") {
            i += 1;
            continue;
        }
        if trimmed.starts_with('=') {
            let level = trimmed.chars().take_while(|&c| c == '=').count();
            if level <= 6 && trimmed.chars().nth(level) == Some(' ') {
                render_heading(ui, trimmed[level..].trim(), level, opts, p);
                i += 1;
                continue;
            }
        }
        if trimmed.starts_with("```") {
            let lang = trimmed.trim_start_matches('`').trim();
            i += 1;
            let mut buf = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                buf.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            render_code_card(ui, &buf.join("\n"), lang, opts, p);
            continue;
        }
        if trimmed.starts_with('$') && trimmed.ends_with('$') && trimmed.len() > 2 {
            render_math_box(ui, trimmed.trim_matches('$').trim(), opts, p);
            i += 1;
            continue;
        }
        if trimmed.starts_with("#set")
            || trimmed.starts_with("#let")
            || trimmed.starts_with("#import")
        {
            ui.label(
                egui::RichText::new(trimmed)
                    .monospace()
                    .size(opts.font_size * 0.88)
                    .color(p.syntax_type),
            );
            i += 1;
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("+ ")) {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("•").color(p.accent_text).size(opts.font_size));
                ui.label(
                    egui::RichText::new(item)
                        .size(opts.font_size)
                        .color(p.text_primary),
                );
            });
            i += 1;
            continue;
        }
        ui.label(
            egui::RichText::new(trimmed)
                .size(opts.font_size)
                .color(p.text_primary),
        );
        i += 1;
    }
}

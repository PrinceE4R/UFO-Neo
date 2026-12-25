use crate::theme::Palette;
use eframe::egui::{self, Color32, FontId, ScrollArea, TextFormat, Ui};
use egui::text::LayoutJob;

/// Shared rendering options for all Phase 1 text viewers.
#[derive(Debug, Clone)]
pub struct TextViewOptions {
    pub wrap: bool,
    pub font_size: f32,
    pub show_line_numbers: bool,
    pub search_query: String,
    pub show_raw_source: bool,
    pub log_filter: LogLevelFilter,
    pub selected_mbox_index: usize,
}

impl Default for TextViewOptions {
    fn default() -> Self {
        Self {
            wrap: false,
            font_size: 14.0,
            show_line_numbers: true,
            search_query: String::new(),
            show_raw_source: false,
            log_filter: LogLevelFilter::All,
            selected_mbox_index: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevelFilter {
    All,
    Error,
    Warn,
    Info,
    Debug,
}

impl LogLevelFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "ALL",
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }
}

/// Count case-insensitive occurrences of `query` in `text`.
pub fn count_search_matches(text: &str, query: &str) -> usize {
    if query.is_empty() {
        return 0;
    }
    let q = query.to_lowercase();
    text.to_lowercase().matches(&q).count()
}

/// Render line-numbered text/source code with lightweight syntax & search highlighting.
/// Uses `ScrollArea::show_rows` when word wrap is off so even huge files stay silky smooth.
pub fn render_source_lines(
    ui: &mut Ui,
    lines: &[String],
    language: &str,
    opts: &TextViewOptions,
    p: &Palette,
    syntax_highlight: bool,
) {
    let total_lines = lines.len().max(1);
    let gutter_digits = total_lines.to_string().len().max(2);
    let gutter_width = (gutter_digits as f32 * opts.font_size * 0.65) + 18.0;
    let row_height = opts.font_size * 1.48;

    let scroll = if opts.wrap {
        ScrollArea::vertical().auto_shrink([false, false])
    } else {
        ScrollArea::both().auto_shrink([false, false])
    };

    if !opts.wrap {
        scroll.show_rows(ui, row_height, lines.len(), |ui, row_range| {
            for idx in row_range {
                let line = &lines[idx];
                ui.horizontal(|ui| {
                    if opts.show_line_numbers {
                        ui.add_sized(
                            [gutter_width, row_height],
                            egui::Label::new(
                                egui::RichText::new(format!("{:>width$}", idx + 1, width = gutter_digits))
                                    .monospace()
                                    .size(opts.font_size * 0.88)
                                    .color(p.text_muted),
                            )
                            .selectable(false),
                        );
                    }
                    let job = build_highlighted_line(
                        line,
                        language,
                        opts.font_size,
                        &opts.search_query,
                        p,
                        syntax_highlight,
                        false,
                    );
                    ui.label(job);
                });
            }
        });
    } else {
        scroll.show(ui, |ui| {
            let max_width = (ui.available_width() - gutter_width - 24.0).max(200.0);
            for (idx, line) in lines.iter().enumerate() {
                ui.horizontal_top(|ui| {
                    if opts.show_line_numbers {
                        ui.add_sized(
                            [gutter_width, row_height],
                            egui::Label::new(
                                egui::RichText::new(format!("{:>width$}", idx + 1, width = gutter_digits))
                                    .monospace()
                                    .size(opts.font_size * 0.88)
                                    .color(p.text_muted),
                            )
                            .selectable(false),
                        );
                    }
                    let mut job = build_highlighted_line(
                        line,
                        language,
                        opts.font_size,
                        &opts.search_query,
                        p,
                        syntax_highlight,
                        true,
                    );
                    job.wrap.max_width = max_width;
                    ui.label(job);
                });
            }
        });
    }
}

pub fn build_highlighted_line(
    line: &str,
    _language: &str,
    font_size: f32,
    search_query: &str,
    p: &Palette,
    syntax: bool,
    wrap: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    if !wrap {
        job.wrap.max_width = f32::INFINITY;
    }

    let font = FontId::monospace(font_size);

    if !search_query.is_empty() {
        append_with_search_highlights(&mut job, line, search_query, font, p.text_primary, p);
        return job;
    }

    if !syntax {
        job.append(
            line,
            0.0,
            TextFormat {
                font_id: font,
                color: p.text_primary,
                ..Default::default()
            },
        );
        return job;
    }

    let trimmed = line.trim_start();
    // Full-line comments (//, #, --, ;, %)
    if trimmed.starts_with("//")
        || trimmed.starts_with('#') && !trimmed.starts_with("#[") && !trimmed.starts_with("#include")
        || trimmed.starts_with("-- ")
        || trimmed.starts_with('%')
    {
        job.append(
            line,
            0.0,
            TextFormat {
                font_id: font,
                color: p.syntax_comment,
                ..Default::default()
            },
        );
        return job;
    }

    // Tokenize line cleanly for strings, comments, numbers, keywords, and types.
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        // Inline `//` comment
        if chars[i] == '/' && i + 1 < len && chars[i + 1] == '/' {
            let rest: String = chars[i..].iter().collect();
            job.append(
                &rest,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: p.syntax_comment,
                    ..Default::default()
                },
            );
            break;
        }

        // String literal
        if chars[i] == '"' || chars[i] == '\'' {
            let quote = chars[i];
            let start = i;
            i += 1;
            while i < len {
                if chars[i] == '\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let tok: String = chars[start..i].iter().collect();
            job.append(
                &tok,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: p.syntax_string,
                    ..Default::default()
                },
            );
            continue;
        }

        // Number literal
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_') {
                i += 1;
            }
            let tok: String = chars[start..i].iter().collect();
            job.append(
                &tok,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: p.syntax_number,
                    ..Default::default()
                },
            );
            continue;
        }

        // Identifier / keyword
        if chars[i].is_ascii_alphabetic() || chars[i] == '_' || chars[i] == '\\' {
            let start = i;
            i += 1;
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let tok: String = chars[start..i].iter().collect();
            let color = if tok.starts_with('\\') || is_keyword(&tok) {
                p.syntax_keyword
            } else if is_type_name(&tok) {
                p.syntax_type
            } else {
                p.text_primary
            };
            job.append(
                &tok,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color,
                    ..Default::default()
                },
            );
            continue;
        }

        // Punctuation / whitespace
        let start = i;
        i += 1;
        while i < len
            && !chars[i].is_ascii_alphanumeric()
            && chars[i] != '_'
            && chars[i] != '"'
            && chars[i] != '\''
            && chars[i] != '/'
            && chars[i] != '\\'
        {
            i += 1;
        }
        let tok: String = chars[start..i].iter().collect();
        job.append(
            &tok,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: p.text_secondary,
                ..Default::default()
            },
        );
    }

    job
}

pub fn append_with_search_highlights(
    job: &mut LayoutJob,
    text: &str,
    query: &str,
    font: FontId,
    base_color: Color32,
    p: &Palette,
) {
    if query.is_empty() {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: font,
                color: base_color,
                ..Default::default()
            },
        );
        return;
    }

    let lower = text.to_lowercase();
    let q_lower = query.to_lowercase();
    let mut cursor = 0;

    while let Some(pos) = lower[cursor..].find(&q_lower) {
        let abs = cursor + pos;
        if abs > cursor {
            if let Some(slice) = text.get(cursor..abs) {
                job.append(
                    slice,
                    0.0,
                    TextFormat {
                        font_id: font.clone(),
                        color: base_color,
                        ..Default::default()
                    },
                );
            }
        }
        let end = (abs + q_lower.len()).min(text.len());
        if let Some(matched) = text.get(abs..end) {
            job.append(
                matched,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: p.on_accent,
                    background: p.accent,
                    ..Default::default()
                },
            );
        }
        cursor = end;
        if cursor >= text.len() {
            break;
        }
    }

    if cursor < text.len() {
        if let Some(tail) = text.get(cursor..) {
            job.append(
                tail,
                0.0,
                TextFormat {
                    font_id: font,
                    color: base_color,
                    ..Default::default()
                },
            );
        }
    }
}

fn is_keyword(tok: &str) -> bool {
    matches!(
        tok,
        "fn" | "pub"
            | "use"
            | "mod"
            | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "let"
            | "mut"
            | "const"
            | "static"
            | "match"
            | "if"
            | "else"
            | "for"
            | "while"
            | "loop"
            | "return"
            | "async"
            | "await"
            | "where"
            | "type"
            | "def"
            | "class"
            | "import"
            | "from"
            | "export"
            | "default"
            | "function"
            | "var"
            | "true"
            | "false"
            | "null"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
            | "SELECT"
            | "FROM"
            | "WHERE"
            | "INSERT"
            | "UPDATE"
            | "DELETE"
            | "CREATE"
            | "TABLE"
            | "BEGIN"
            | "END"
    )
}

fn is_type_name(tok: &str) -> bool {
    matches!(
        tok,
        "Self"
            | "String"
            | "str"
            | "Vec"
            | "Option"
            | "Result"
            | "usize"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "f32"
            | "f64"
            | "bool"
            | "int"
            | "float"
            | "void"
            | "char"
    ) || (tok.len() > 1
        && tok.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && tok.chars().any(|c| c.is_ascii_lowercase()))
}

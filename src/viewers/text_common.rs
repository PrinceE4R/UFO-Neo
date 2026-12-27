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
            wrap: true,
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

#[derive(Clone, Copy, Debug)]
struct AutoScrollState {
    anchor: egui::Pos2,
    latched: bool,
    moved_far: bool,
}

fn autoscroll_velocity(delta: f32) -> f32 {
    let abs = delta.abs();
    if abs <= 10.0 {
        0.0
    } else {
        let eff = abs - 10.0;
        let mag = (eff * 0.20 + eff.powf(1.38) * 0.036).min(135.0);
        delta.signum() * mag
    }
}

/// Universal Chrome-style Middle-Mouse Auto-Scroll (hold middle button and move cursor away
/// from anchor to scroll fast in any direction, or quick-click middle button to toggle latch)
/// plus Alt + Left-Click 1:1 grab panning — never interferes with normal Left-Click selection.
pub fn handle_middle_or_alt_pan(ui: &mut Ui) {
    let clip = ui.clip_rect();
    let state_id = ui.id().with("ufo_middle_autoscroll");
    let mut state: Option<AutoScrollState> = ui.ctx().data(|d| d.get_temp(state_id));

    let (
        mid_pressed,
        mid_down,
        mid_released,
        cancel_clicked,
        alt_left,
        pointer_pos,
        pointer_delta,
        dt,
    ) = ui.ctx().input(|i| {
        let pos = i.pointer.interact_pos().or_else(|| i.pointer.hover_pos());
        let mid_p = i.pointer.button_pressed(egui::PointerButton::Middle);
        let mid_d = i.pointer.button_down(egui::PointerButton::Middle);
        let mid_r = i.pointer.button_released(egui::PointerButton::Middle);
        let cancel = i.pointer.button_pressed(egui::PointerButton::Primary)
            || i.pointer.button_pressed(egui::PointerButton::Secondary)
            || i.key_pressed(egui::Key::Escape);
        let alt_l = i.modifiers.alt && i.pointer.button_down(egui::PointerButton::Primary);
        (mid_p, mid_d, mid_r, cancel, alt_l, pos, i.pointer.delta(), i.stable_dt)
    });

    let in_rect = pointer_pos.map_or(false, |pos| clip.contains(pos));

    // Toggle off if already latched and user clicks any mouse button or presses Escape
    if let Some(st) = state {
        if st.latched && (mid_pressed || cancel_clicked) {
            state = None;
        }
    } else if mid_pressed && in_rect {
        if let Some(pos) = pointer_pos {
            state = Some(AutoScrollState {
                anchor: pos,
                latched: false,
                moved_far: false,
            });
        }
    }

    if let Some(mut st) = state {
        if let Some(pos) = pointer_pos {
            let offset = pos - st.anchor;
            if offset.length() > 14.0 {
                st.moved_far = true;
            }

            if mid_released && !st.latched {
                if st.moved_far {
                    // Hold-and-drag auto-scroll ends immediately on release
                    state = None;
                } else {
                    // Quick middle-click latches Chrome-style auto-scroll until next click/Esc
                    st.latched = true;
                    state = Some(st);
                }
            } else if !mid_down && !st.latched {
                state = None;
            } else {
                // Active auto-scroll: compute frame-rate independent velocity from anchor offset
                let scale = (dt * 60.0).clamp(0.25, 3.0);
                let vx = autoscroll_velocity(offset.x) * scale;
                let vy = autoscroll_velocity(offset.y) * scale;

                if vx.abs() > 0.01 || vy.abs() > 0.01 {
                    ui.scroll_with_delta(egui::Vec2::new(-vx, -vy));
                }

                // Set directional cursor icon
                let cursor = if offset.y.abs() > 10.0 && offset.x.abs() <= 10.0 {
                    egui::CursorIcon::ResizeVertical
                } else if offset.x.abs() > 10.0 && offset.y.abs() <= 10.0 {
                    egui::CursorIcon::ResizeHorizontal
                } else {
                    egui::CursorIcon::AllScroll
                };
                ui.ctx().set_cursor_icon(cursor);

                // Draw crisp Chrome-style anchor ring + directional pips on foreground layer
                let fg = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    state_id.with("hud"),
                ));
                let ring_bg = Color32::from_rgba_unmultiplied(12, 12, 14, 215);
                let ring_fg = Color32::from_rgba_unmultiplied(242, 242, 246, 235);
                let accent_stroke = egui::Stroke::new(1.4, ring_fg);
                fg.circle_filled(st.anchor, 13.0, ring_bg);
                fg.circle_stroke(st.anchor, 13.0, accent_stroke);
                fg.circle_filled(st.anchor, 2.5, ring_fg);
                // Up / down / left / right mini arrows inside the anchor ring
                let a = st.anchor;
                fg.line_segment(
                    [egui::pos2(a.x - 3.0, a.y - 6.0), egui::pos2(a.x, a.y - 9.0)],
                    accent_stroke,
                );
                fg.line_segment(
                    [egui::pos2(a.x + 3.0, a.y - 6.0), egui::pos2(a.x, a.y - 9.0)],
                    accent_stroke,
                );
                fg.line_segment(
                    [egui::pos2(a.x - 3.0, a.y + 6.0), egui::pos2(a.x, a.y + 9.0)],
                    accent_stroke,
                );
                fg.line_segment(
                    [egui::pos2(a.x + 3.0, a.y + 6.0), egui::pos2(a.x, a.y + 9.0)],
                    accent_stroke,
                );
                if offset.length() > 16.0 {
                    fg.line_segment(
                        [st.anchor, pos],
                        egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(242, 242, 246, 70)),
                    );
                }

                ui.ctx().request_repaint();
                state = Some(st);
            }
        } else if !mid_down && !st.latched {
            state = None;
        }
    }

    ui.ctx().data_mut(|d| {
        if let Some(st) = state {
            d.insert_temp(state_id, st);
        } else {
            d.remove::<AutoScrollState>(state_id);
        }
    });

    // Bonus: Alt + Left-Click 1:1 grab panning when auto-scroll is not active
    if state.is_none() && alt_left && in_rect {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if pointer_delta != egui::Vec2::ZERO {
            ui.scroll_with_delta(pointer_delta);
            ui.ctx().request_repaint();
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
    // Capture exact viewport width BEFORE entering ScrollArea so word wrap strictly fits even narrow split panes
    let viewport_w = ui.available_width().max(180.0);
    let code_w = (viewport_w
        - if opts.show_line_numbers {
            gutter_width + 28.0
        } else {
            20.0
        })
    .max(120.0);

    let scroll = if opts.wrap {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .drag_to_scroll(false)
    } else {
        ScrollArea::both()
            .auto_shrink([false, false])
            .drag_to_scroll(false)
    };

    // Use a single read-only syntax-highlighted TextEdit for files up to 12,000 lines so multi-line
    // click-and-drag text selection never loses focus or scrolls unexpectedly!
    if lines.len() <= 12_000 {
        let joined = lines.join("\n");
        let font_size = opts.font_size;
        let search_q = opts.search_query.clone();
        let wrap = opts.wrap;
        let lang = language.to_string();
        let palette = *p;

        scroll.show(ui, |ui| {
            handle_middle_or_alt_pan(ui);
            if wrap {
                ui.set_max_width(viewport_w - 8.0);
            }
            ui.horizontal_top(|ui| {
                if opts.show_line_numbers {
                    let mut gutter = String::with_capacity(lines.len() * (gutter_digits + 1));
                    for idx in 0..lines.len() {
                        if idx > 0 {
                            gutter.push('\n');
                        }
                        gutter.push_str(&format!("{:>width$}", idx + 1, width = gutter_digits));
                    }
                    ui.add_sized(
                        [gutter_width, 0.0],
                        egui::Label::new(
                            egui::RichText::new(gutter)
                                .monospace()
                                .size(font_size)
                                .color(p.text_muted),
                        )
                        .selectable(false),
                    );
                }

                let mut layouter = |ui: &Ui, buf: &str, _wrap_width: f32| {
                    let text = buf;
                    let mut full_job = LayoutJob::default();
                    full_job.wrap.max_width = if wrap { code_w } else { f32::INFINITY };
                    full_job.wrap.break_anywhere = wrap;
                    for (idx, line) in text.split('\n').enumerate() {
                        if idx > 0 {
                            full_job.append(
                                "\n",
                                0.0,
                                TextFormat {
                                    font_id: FontId::monospace(font_size),
                                    color: palette.text_primary,
                                    ..Default::default()
                                },
                            );
                        }
                        let line_job = build_highlighted_line(
                            line,
                            &lang,
                            font_size,
                            &search_q,
                            &palette,
                            syntax_highlight,
                            wrap,
                        );
                        for sec in line_job.sections {
                            let start = full_job.text.len();
                            let slice = &line_job.text[sec.byte_range];
                            full_job.text.push_str(slice);
                            let end = full_job.text.len();
                            full_job.sections.push(egui::text::LayoutSection {
                                leading_space: sec.leading_space,
                                byte_range: start..end,
                                format: sec.format,
                            });
                        }
                    }
                    ui.fonts(|f| f.layout_job(full_job))
                };

                let mut ro_str: &str = joined.as_str();
                ui.add(
                    egui::TextEdit::multiline(&mut ro_str)
                        .frame(false)
                        .desired_width(if wrap { code_w } else { f32::INFINITY })
                        .layouter(&mut layouter),
                );
            });
        });
        return;
    }

    // Virtualized fallback for massive files (> 12,000 lines)
    scroll.show_rows(ui, row_height, lines.len(), |ui, row_range| {
        handle_middle_or_alt_pan(ui);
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
                let mut job = build_highlighted_line(
                    line,
                    language,
                    opts.font_size,
                    &opts.search_query,
                    p,
                    syntax_highlight,
                    opts.wrap,
                );
                job.wrap.max_width = if opts.wrap { code_w } else { f32::INFINITY };
                job.wrap.break_anywhere = opts.wrap;
                ui.label(job);
            });
        }
    });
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

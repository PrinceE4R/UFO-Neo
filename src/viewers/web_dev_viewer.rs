use crate::theme::Palette;
use base64::Engine;
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, CursorIcon, Margin, RichText, ScrollArea,
    Sense, Stroke, TextureHandle, TextureOptions, Ui, Vec2,
};
use std::collections::HashMap;

/// Rich renderer for Jupyter Notebooks (.ipynb): Markdown cells, syntax-badged Code cells,
/// text/error outputs, and inline base64 PNG/JPEG plot images.
pub fn render_jupyter_notebook(
    ui: &mut Ui,
    source: &str,
    p: &Palette,
    tex_cache: &mut HashMap<String, TextureHandle>,
) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(source) else {
        ui.label(
            RichText::new("Unable to parse Jupyter Notebook JSON — switch to SOURCE view to inspect raw text.")
                .color(p.text_secondary),
        );
        return;
    };

    let kernel = val
        .pointer("/metadata/kernelspec/display_name")
        .and_then(|v| v.as_str())
        .unwrap_or("Python");
    let lang = val
        .pointer("/metadata/language_info/name")
        .and_then(|v| v.as_str())
        .unwrap_or("python");
    let cells = val
        .get("cells")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    ScrollArea::vertical()
        .id_salt("ufo_ipynb_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    // Notebook header banner
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("JUPYTER NOTEBOOK  ·  {} ({})", kernel.to_uppercase(), lang.to_uppercase()))
                                .monospace()
                                .size(11.5)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(format!("{} CELLS", cells.len()))
                                .monospace()
                                .size(10.5)
                                .color(p.text_secondary),
                        );
                    });
                    ui.add_space(12.0);

                    for (idx, cell) in cells.iter().enumerate() {
                        let ctype = cell.get("cell_type").and_then(|v| v.as_str()).unwrap_or("code");
                        let cell_src = json_lines_to_string(cell.get("source"));
                        let exec_cnt = cell
                            .get("execution_count")
                            .and_then(|v| v.as_i64())
                            .map(|n| format!("[{}]", n))
                            .unwrap_or_else(|| "[ ]".to_string());

                        match ctype {
                            "markdown" => {
                                egui::Frame::NONE
                                    .fill(p.bg_canvas)
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        for line in cell_src.lines() {
                                            let trimmed = line.trim_start();
                                            if let Some(h1) = trimmed.strip_prefix("# ") {
                                                ui.label(RichText::new(h1).size(20.0).strong().color(p.text_primary));
                                            } else if let Some(h2) = trimmed.strip_prefix("## ") {
                                                ui.label(RichText::new(h2).size(16.5).strong().color(p.accent));
                                            } else if let Some(h3) = trimmed.strip_prefix("### ") {
                                                ui.label(RichText::new(h3).size(14.0).strong().color(p.text_primary));
                                            } else {
                                                ui.label(RichText::new(line).size(13.0).color(p.text_primary));
                                            }
                                        }
                                    });
                            }
                            _ => {
                                // Code cell
                                egui::Frame::NONE
                                    .fill(p.bg_surface)
                                    .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("In {}", exec_cnt))
                                                    .monospace()
                                                    .size(10.5)
                                                    .strong()
                                                    .color(p.accent),
                                            );
                                            ui.label(
                                                RichText::new(lang.to_uppercase())
                                                    .monospace()
                                                    .size(9.5)
                                                    .color(p.text_secondary),
                                            );
                                        });
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(&cell_src)
                                                .monospace()
                                                .size(12.0)
                                                .color(p.text_primary),
                                        );
                                    });

                                // Outputs
                                if let Some(outputs) = cell.get("outputs").and_then(|v| v.as_array()) {
                                    for (oi, out) in outputs.iter().enumerate() {
                                        let otype = out.get("output_type").and_then(|v| v.as_str()).unwrap_or("");
                                        ui.add_space(4.0);
                                        egui::Frame::NONE
                                            .fill(p.bg_surface_alt)
                                            .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::symmetric(12, 8))
                                            .show(ui, |ui| {
                                                if otype == "stream" {
                                                    let txt = json_lines_to_string(out.get("text"));
                                                    ui.label(RichText::new(txt).monospace().size(11.5).color(p.text_primary));
                                                } else if otype == "error" {
                                                    let ename = out.get("ename").and_then(|v| v.as_str()).unwrap_or("Error");
                                                    let evalue = out.get("evalue").and_then(|v| v.as_str()).unwrap_or("");
                                                    ui.label(
                                                        RichText::new(format!("{}: {}", ename, evalue))
                                                            .monospace()
                                                            .size(11.5)
                                                            .color(Color32::from_rgb(255, 95, 85)),
                                                    );
                                                } else if let Some(data) = out.get("data") {
                                                    // Inline base64 PNG / JPEG plot image
                                                    let img_b64 = data
                                                        .get("image/png")
                                                        .or_else(|| data.get("image/jpeg"))
                                                        .map(|v| json_lines_to_string(Some(v)));
                                                    if let Some(b64) = img_b64 {
                                                        let key = format!("ipynb_img_{}_{}", idx, oi);
                                                        if !tex_cache.contains_key(&key) {
                                                            let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
                                                            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&clean) {
                                                                if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                                                                    let rgba = dyn_img.to_rgba8();
                                                                    let ci = ColorImage::from_rgba_unmultiplied(
                                                                        [rgba.width() as usize, rgba.height() as usize],
                                                                        rgba.as_raw(),
                                                                    );
                                                                    let tex = ui.ctx().load_texture(&key, ci, TextureOptions::LINEAR);
                                                                    tex_cache.insert(key.clone(), tex);
                                                                }
                                                            }
                                                        }
                                                        if let Some(tex) = tex_cache.get(&key) {
                                                            let sz = tex.size_vec2();
                                                            let max_w = ui.available_width().min(720.0);
                                                            let scale = (max_w / sz.x.max(1.0)).min(1.0);
                                                            ui.image((tex.id(), sz * scale));
                                                        }
                                                    } else if let Some(tp) = data.get("text/plain") {
                                                        let txt = json_lines_to_string(Some(tp));
                                                        ui.label(RichText::new(txt).monospace().size(11.5).color(p.text_primary));
                                                    }
                                                }
                                            });
                                    }
                                }
                            }
                        }
                        ui.add_space(10.0);
                    }
                });
        });
}

fn json_lines_to_string(v: Option<&serde_json::Value>) -> String {
    match v {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

/// Rich Network Waterfall viewer for HTTP Archive (.har) files.
pub fn render_har_viewer(ui: &mut Ui, source: &str, p: &Palette) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(source) else {
        ui.label(RichText::new("Invalid HAR JSON — switch to SOURCE view.").color(p.text_secondary));
        return;
    };
    let entries = val
        .pointer("/log/entries")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let sel_id = ui.id().with("har_selected_idx");
    let mut selected: Option<usize> = ui.ctx().data_mut(|d| d.get_temp(sel_id));
    let filter_id = ui.id().with("har_filter_text");
    let mut filter: String = ui.ctx().data_mut(|d| d.get_temp(filter_id)).unwrap_or_default();

    let max_time = entries
        .iter()
        .filter_map(|e| e.get("time").and_then(|t| t.as_f64()))
        .fold(1.0f64, f64::max);

    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(16, 8))
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("HTTP ARCHIVE WATERFALL  ·  {} REQUESTS", entries.len()))
                        .monospace()
                        .size(11.0)
                        .strong()
                        .color(p.accent),
                );
                ui.add_space(12.0);
                crate::theme::pill_search_bar(ui, &mut filter, "Filter URL / method / status...", 250.0, false, p);
            });
        });

    let q = filter.trim().to_ascii_lowercase();
    ScrollArea::vertical()
        .id_salt("ufo_har_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(18, 12))
                .show(ui, |ui| {
                    egui::Grid::new("har_grid")
                        .num_columns(6)
                        .spacing([14.0, 5.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for h in ["METHOD", "STATUS", "URL", "TYPE", "SIZE", "TIME"] {
                                ui.label(RichText::new(h).monospace().size(10.5).strong().color(p.text_secondary));
                            }
                            ui.end_row();
                            for (i, e) in entries.iter().enumerate() {
                                let method = e.pointer("/request/method").and_then(|v| v.as_str()).unwrap_or("GET");
                                let url = e.pointer("/request/url").and_then(|v| v.as_str()).unwrap_or("");
                                let status = e.pointer("/response/status").and_then(|v| v.as_i64()).unwrap_or(0);
                                let mime = e.pointer("/response/content/mimeType").and_then(|v| v.as_str()).unwrap_or("-");
                                let size = e.pointer("/response/content/size").and_then(|v| v.as_i64()).unwrap_or(0);
                                let time_ms = e.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0);

                                if !q.is_empty()
                                    && !url.to_ascii_lowercase().contains(&q)
                                    && !method.to_ascii_lowercase().contains(&q)
                                    && !status.to_string().contains(&q)
                                {
                                    continue;
                                }

                                let status_col = if (200..300).contains(&status) {
                                    Color32::from_rgb(90, 220, 120)
                                } else if (300..400).contains(&status) {
                                    Color32::from_rgb(245, 200, 75)
                                } else {
                                    Color32::from_rgb(255, 95, 85)
                                };

                                ui.label(RichText::new(method).monospace().size(10.5).strong().color(p.accent));
                                ui.label(RichText::new(status.to_string()).monospace().size(10.5).color(status_col));
                                let short_url = if url.len() > 68 { format!("{}...", &url[..65]) } else { url.to_string() };
                                let resp = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(short_url)
                                                .monospace()
                                                .size(10.5)
                                                .color(if selected == Some(i) { p.accent } else { p.text_primary }),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                if resp.clicked() {
                                    selected = Some(i);
                                }
                                ui.label(RichText::new(mime.split(';').next().unwrap_or(mime)).monospace().size(10.0).color(p.text_secondary));
                                ui.label(RichText::new(format!("{} B", size.max(0))).monospace().size(10.0).color(p.text_secondary));
                                // Timing mini waterfall bar
                                ui.horizontal(|ui| {
                                    let bar_w = ((time_ms / max_time) as f32 * 64.0).clamp(2.0, 64.0);
                                    let (r, _) = ui.allocate_exact_size(Vec2::new(66.0, 10.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(r.min, Vec2::new(bar_w, 8.0)),
                                        CornerRadius::same(3),
                                        p.accent,
                                    );
                                    ui.label(RichText::new(format!("{:.0}ms", time_ms)).monospace().size(10.0).color(p.text_primary));
                                });
                                ui.end_row();
                            }
                        });

                    if let Some(idx) = selected {
                        if let Some(entry) = entries.get(idx) {
                            ui.add_space(14.0);
                            egui::Frame::NONE
                                .fill(p.bg_surface_alt)
                                .stroke(Stroke::new(1.0_f32, p.accent))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    let full_url = entry.pointer("/request/url").and_then(|v| v.as_str()).unwrap_or("");
                                    ui.label(RichText::new(format!("SELECTED REQUEST #{}", idx + 1)).monospace().size(10.5).strong().color(p.accent));
                                    ui.label(RichText::new(full_url).monospace().size(11.0).color(p.text_primary));
                                    if let Some(hdrs) = entry.pointer("/response/headers").and_then(|v| v.as_array()) {
                                        ui.add_space(6.0);
                                        ui.label(RichText::new("RESPONSE HEADERS:").monospace().size(10.0).color(p.text_secondary));
                                        for h in hdrs.iter().take(16) {
                                            let n = h.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                            let v = h.get("value").and_then(|v| v.as_str()).unwrap_or("");
                                            ui.label(RichText::new(format!("{}: {}", n, v)).monospace().size(10.5).color(p.text_primary));
                                        }
                                    }
                                });
                        }
                    }
                });
        });

    ui.ctx().data_mut(|d| {
        d.insert_temp(sel_id, selected);
        d.insert_temp(filter_id, filter);
    });
}

/// Rich Feed Reader view for RSS (.rss) and Atom (.atom) XML feeds.
pub fn render_feed_viewer(ui: &mut Ui, source: &str, p: &Palette) {
    let items = parse_feed_items(source);
    ScrollArea::vertical()
        .id_salt("ufo_feed_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("RSS / ATOM FEED  ·  {} ITEMS", items.len()))
                            .monospace()
                            .size(11.5)
                            .strong()
                            .color(p.accent),
                    );
                    ui.add_space(12.0);
                    for item in &items {
                        egui::Frame::NONE
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0_f32, p.border_subtle))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.label(RichText::new(&item.title).size(15.0).strong().color(p.text_primary));
                                if !item.date.is_empty() || !item.link.is_empty() {
                                    ui.add_space(2.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if !item.date.is_empty() {
                                            ui.label(RichText::new(&item.date).monospace().size(10.5).color(p.accent));
                                        }
                                        if !item.link.is_empty() {
                                            ui.hyperlink_to(
                                                RichText::new(&item.link).monospace().size(10.5).color(p.text_secondary),
                                                &item.link,
                                            );
                                        }
                                    });
                                }
                                if !item.summary.is_empty() {
                                    ui.add_space(6.0);
                                    ui.label(RichText::new(&item.summary).size(12.5).color(p.text_secondary));
                                }
                            });
                        ui.add_space(8.0);
                    }
                });
        });
}

struct FeedItem {
    title: String,
    link: String,
    date: String,
    summary: String,
}

fn parse_feed_items(xml: &str) -> Vec<FeedItem> {
    let mut out = Vec::new();
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut in_item = false;
    let mut cur_tag = String::new();
    let mut cur = FeedItem {
        title: String::new(),
        link: String::new(),
        date: String::new(),
        summary: String::new(),
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if name == "item" || name == "entry" {
                    in_item = true;
                    cur = FeedItem {
                        title: String::new(),
                        link: String::new(),
                        date: String::new(),
                        summary: String::new(),
                    };
                } else if in_item {
                    cur_tag = name.clone();
                    if name == "link" {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"href" {
                                cur.link = String::from_utf8_lossy(&attr.value).into_owned();
                            }
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if in_item && name == "link" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"href" {
                            cur.link = String::from_utf8_lossy(&attr.value).into_owned();
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_item => {
                let txt = t.unescape().map(|c| c.into_owned()).unwrap_or_default();
                let txt = txt.trim();
                if txt.is_empty() {
                    continue;
                }
                match cur_tag.as_str() {
                    "title" => cur.title.push_str(txt),
                    "link" if cur.link.is_empty() => cur.link.push_str(txt),
                    "pubdate" | "published" | "updated" => {
                        if cur.date.is_empty() {
                            cur.date.push_str(txt);
                        }
                    }
                    "description" | "summary" | "content" => {
                        if cur.summary.len() < 400 {
                            cur.summary.push_str(txt);
                        }
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if name == "item" || name == "entry" {
                    if !cur.title.is_empty() || !cur.link.is_empty() {
                        out.push(cur);
                    }
                    cur = FeedItem {
                        title: String::new(),
                        link: String::new(),
                        date: String::new(),
                        summary: String::new(),
                    };
                    in_item = false;
                }
                cur_tag.clear();
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// Rich HTTP / REST request cards viewer (.http, .rest)
pub fn render_http_request_viewer(ui: &mut Ui, source: &str, p: &Palette) {
    let blocks: Vec<&str> = source.split("###").map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    ScrollArea::vertical()
        .id_salt("ufo_http_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("HTTP / REST COLLECTION  ·  {} REQUESTS", blocks.len()))
                            .monospace()
                            .size(11.5)
                            .strong()
                            .color(p.accent),
                    );
                    ui.add_space(10.0);
                    for (i, blk) in blocks.iter().enumerate() {
                        egui::Frame::NONE
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0_f32, p.border_subtle))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.label(RichText::new(format!("REQUEST #{}", i + 1)).monospace().size(10.0).color(p.accent));
                                ui.add_space(4.0);
                                ui.label(RichText::new(*blk).monospace().size(11.5).color(p.text_primary));
                            });
                        ui.add_space(8.0);
                    }
                });
        });
}

/// Rich JSON / WebManifest / SourceMap structured tree & summary viewer
pub fn render_json_rich_viewer(ui: &mut Ui, source: &str, p: &Palette) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(source) else {
        ui.label(
            RichText::new("JSON contains comments or trailing commas (JSONC/JSON5) — switch to SOURCE view for syntax-highlighted text.")
                .color(p.text_secondary),
        );
        return;
    };
    ScrollArea::vertical()
        .id_salt("ufo_json_tree_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(22, 16))
                .show(ui, |ui| {
                    // Special Source Map (.map) summary if applicable
                    if val.get("version").and_then(|v| v.as_i64()) == Some(3) && val.get("mappings").is_some() {
                        let srcs = val.get("sources").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                        let names = val.get("names").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                        ui.label(
                            RichText::new(format!("JAVASCRIPT SOURCE MAP v3  ·  {} SOURCES  ·  {} SYMBOLS", srcs, names))
                                .monospace()
                                .size(11.5)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(10.0);
                    }
                    render_json_node(ui, "root", &val, p, 0);
                });
        });
}

fn render_json_node(ui: &mut Ui, key: &str, val: &serde_json::Value, p: &Palette, depth: usize) {
    if depth > 12 {
        ui.label(RichText::new("... (max depth)").monospace().size(11.0).color(p.text_secondary));
        return;
    }
    match val {
        serde_json::Value::Object(map) => {
            egui::CollapsingHeader::new(
                RichText::new(format!("{}  {{ {} keys }}", key, map.len()))
                    .monospace()
                    .size(11.5)
                    .color(p.accent),
            )
            .default_open(depth < 2)
            .show(ui, |ui| {
                for (k, v) in map.iter().take(250) {
                    render_json_node(ui, k, v, p, depth + 1);
                }
            });
        }
        serde_json::Value::Array(arr) => {
            egui::CollapsingHeader::new(
                RichText::new(format!("{}  [ {} items ]", key, arr.len()))
                    .monospace()
                    .size(11.5)
                    .color(p.accent),
            )
            .default_open(depth < 1)
            .show(ui, |ui| {
                for (i, v) in arr.iter().take(200).enumerate() {
                    render_json_node(ui, &format!("[{}]", i), v, p, depth + 1);
                }
            });
        }
        _ => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}:", key)).monospace().size(11.5).color(p.text_secondary));
                let s = match val {
                    serde_json::Value::String(st) => {
                        if st.len() > 160 {
                            format!("\"{}...\"", &st[..157])
                        } else {
                            format!("\"{}\"", st)
                        }
                    }
                    _ => val.to_string(),
                };
                ui.label(RichText::new(s).monospace().size(11.5).color(p.text_primary));
            });
        }
    }
}

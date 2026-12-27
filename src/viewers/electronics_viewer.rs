use crate::detector::ElectronicsKind;
use crate::theme::{pill_button, pill_search_bar, Palette};
use eframe::egui::{
    self, CornerRadius, CursorIcon, FontId, Margin, Pos2, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronicsTab {
    Visual,
    Summary,
    Source,
}

#[derive(Debug, Clone)]
pub struct PcbSegment {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

#[derive(Debug, Clone)]
pub struct PcbPad {
    pub x: f64,
    pub y: f64,
    pub is_drill: bool,
}

#[derive(Debug, Clone)]
pub struct VcdSignal {
    pub id: String,
    pub name: String,
    pub width: usize,
    pub transitions: Vec<(u64, String)>,
}

#[derive(Debug, Clone)]
pub struct FirmwareBlock {
    pub addr: u64,
    pub len: usize,
    pub label: String,
}

pub struct ElectronicsViewerState {
    pub path: PathBuf,
    pub kind: ElectronicsKind,
    pub format_name: String,
    pub tab: ElectronicsTab,
    pub summary_kv: Vec<(String, String)>,
    pub source_preview: String,
    pub search_query: String,

    // Gerber / Excellon 2D PCB geometry
    pub pcb_segments: Vec<PcbSegment>,
    pub pcb_pads: Vec<PcbPad>,
    pub pcb_zoom: f32,
    pub pcb_pan: Vec2,

    // VCD Digital Logic Analyzer waveforms
    pub vcd_signals: Vec<VcdSignal>,
    pub vcd_max_time: u64,
    pub vcd_zoom: f32,

    // Intel HEX / UF2 Firmware memory map
    pub fw_blocks: Vec<FirmwareBlock>,
}

impl ElectronicsViewerState {
    pub fn load(path: &Path, kind: ElectronicsKind, format_name: String) -> Self {
        let total_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let bytes = read_bounded(path, 8 * 1024 * 1024);
        let text = String::from_utf8_lossy(&bytes).into_owned();

        let mut summary_kv = vec![
            ("FORMAT".into(), format_name.clone()),
            ("FILE SIZE".into(), format!("{:.1} KB", total_size as f64 / 1024.0)),
        ];
        let mut pcb_segments = Vec::new();
        let mut pcb_pads = Vec::new();
        let mut vcd_signals = Vec::new();
        let mut vcd_max_time = 100u64;
        let mut fw_blocks = Vec::new();

        match kind {
            ElectronicsKind::Gerber => {
                parse_gerber(&text, &mut pcb_segments, &mut pcb_pads, &mut summary_kv);
            }
            ElectronicsKind::Drill => {
                parse_excellon(&text, &mut pcb_pads, &mut summary_kv);
            }
            ElectronicsKind::Waveform => {
                vcd_max_time = parse_vcd(&text, &mut vcd_signals, &mut summary_kv);
            }
            ElectronicsKind::Firmware => {
                if bytes.len() >= 512 && bytes[0..4] == [0x55, 0x46, 0x32, 0x0A] {
                    parse_uf2(&bytes, &mut fw_blocks, &mut summary_kv);
                } else if text.trim_start().starts_with(':') {
                    parse_intel_hex(&text, &mut fw_blocks, &mut summary_kv);
                } else {
                    summary_kv.push(("FIRMWARE CONTAINER".into(), format_name.clone()));
                }
            }
            ElectronicsKind::PcbCad | ElectronicsKind::Spice | ElectronicsKind::NetlistBom => {
                parse_cad_spice_summary(&text, kind, &mut summary_kv);
            }
        }

        let has_visual = !pcb_segments.is_empty()
            || !pcb_pads.is_empty()
            || !vcd_signals.is_empty()
            || !fw_blocks.is_empty();
        let default_tab = if has_visual {
            ElectronicsTab::Visual
        } else {
            ElectronicsTab::Summary
        };

        let source_preview: String = text.lines().take(2500).collect::<Vec<_>>().join("\n");

        Self {
            path: path.to_path_buf(),
            kind,
            format_name,
            tab: default_tab,
            summary_kv,
            source_preview,
            search_query: String::new(),
            pcb_segments,
            pcb_pads,
            pcb_zoom: 1.0,
            pcb_pan: Vec2::ZERO,
            vcd_signals,
            vcd_max_time,
            vcd_zoom: 1.0,
            fw_blocks,
        }
    }
}

fn read_bounded(path: &Path, limit: usize) -> Vec<u8> {
    let Ok(f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut buf = Vec::new();
    let _ = f.take(limit as u64).read_to_end(&mut buf);
    buf
}

fn parse_gerber(
    text: &str,
    segs: &mut Vec<PcbSegment>,
    pads: &mut Vec<PcbPad>,
    kv: &mut Vec<(String, String)>,
) {
    let mut units = "mm";
    let mut dec_scale = 10_000.0f64;
    let mut cur_x = 0.0f64;
    let mut cur_y = 0.0f64;
    let mut aperture_defs = 0usize;

    for raw in text.split('*') {
        let cmd = raw.trim();
        if cmd.is_empty() {
            continue;
        }
        if cmd.contains("%MOIN") {
            units = "inch";
        } else if cmd.contains("%MOMM") {
            units = "mm";
        } else if cmd.contains("%FS") {
            if let Some(xpos) = cmd.find('X') {
                let d_ch = cmd.as_bytes().get(xpos + 2).copied().unwrap_or(b'4');
                if (b'1'..=b'6').contains(&d_ch) {
                    dec_scale = 10f64.powi((d_ch - b'0') as i32);
                }
            }
        } else if cmd.contains("%ADD") {
            aperture_defs += 1;
        } else if cmd.starts_with('X') || cmd.starts_with('Y') || cmd.starts_with("G01X") || cmd.starts_with("G01Y") {
            let mut nx = cur_x;
            let mut ny = cur_y;
            let mut dcode = 0u8;
            if let Some(v) = extract_coord(cmd, 'X') {
                nx = v / dec_scale;
            }
            if let Some(v) = extract_coord(cmd, 'Y') {
                ny = v / dec_scale;
            }
            if cmd.ends_with("D01") || cmd.ends_with("D1") {
                dcode = 1;
            } else if cmd.ends_with("D02") || cmd.ends_with("D2") {
                dcode = 2;
            } else if cmd.ends_with("D03") || cmd.ends_with("D3") {
                dcode = 3;
            }
            if dcode == 1 && segs.len() < 40_000 {
                segs.push(PcbSegment { x0: cur_x, y0: cur_y, x1: nx, y1: ny });
            } else if dcode == 3 && pads.len() < 20_000 {
                pads.push(PcbPad { x: nx, y: ny, is_drill: false });
            }
            cur_x = nx;
            cur_y = ny;
        }
    }
    kv.push(("UNITS".into(), units.into()));
    kv.push(("APERTURES".into(), aperture_defs.to_string()));
    kv.push(("COPPER TRACES".into(), segs.len().to_string()));
    kv.push(("FLASHED PADS".into(), pads.len().to_string()));
}

fn extract_coord(s: &str, axis: char) -> Option<f64> {
    let idx = s.find(axis)?;
    let rest = &s[idx + 1..];
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-' || *c == '+' || *c == '.')
        .collect();
    num.parse::<f64>().ok()
}

fn parse_excellon(text: &str, pads: &mut Vec<PcbPad>, kv: &mut Vec<(String, String)>) {
    let mut tools = 0usize;
    let mut metric = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("METRIC") {
            metric = true;
        } else if t.starts_with('T') && t.contains('C') {
            tools += 1;
        } else if t.starts_with('X') && t.contains('Y') {
            if let (Some(x), Some(y)) = (extract_coord(t, 'X'), extract_coord(t, 'Y')) {
                if pads.len() < 30_000 {
                    pads.push(PcbPad { x, y, is_drill: true });
                }
            }
        }
    }
    kv.push(("UNITS".into(), if metric { "Metric (mm)" } else { "Imperial (inch)" }.into()));
    kv.push(("DRILL TOOLS".into(), tools.to_string()));
    kv.push(("DRILL HITS".into(), pads.len().to_string()));
}

fn parse_vcd(text: &str, signals: &mut Vec<VcdSignal>, kv: &mut Vec<(String, String)>) -> u64 {
    let mut id_to_idx: HashMap<String, usize> = HashMap::new();
    let mut timescale = String::from("1ns");
    let mut cur_time = 0u64;
    let mut in_timescale = false;

    for line in text.lines().take(120_000) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with("$timescale") {
            in_timescale = !t.contains("$end");
            continue;
        }
        if in_timescale {
            if t.contains("$end") {
                in_timescale = false;
            } else {
                timescale = t.to_string();
            }
            continue;
        }
        if t.starts_with("$var") {
            let parts: Vec<&str> = t.split_whitespace().collect();
            if parts.len() >= 5 {
                let width = parts[2].parse::<usize>().unwrap_or(1);
                let id = parts[3].to_string();
                let name = parts[4].to_string();
                if !id_to_idx.contains_key(&id) && signals.len() < 48 {
                    let idx = signals.len();
                    id_to_idx.insert(id.clone(), idx);
                    signals.push(VcdSignal {
                        id,
                        name,
                        width,
                        transitions: Vec::new(),
                    });
                }
            }
        } else if let Some(ts) = t.strip_prefix('#') {
            if let Ok(v) = ts.trim().parse::<u64>() {
                cur_time = v;
            }
        } else if t.starts_with('0') || t.starts_with('1') || t.starts_with('x') || t.starts_with('z') {
            let val = &t[0..1];
            let id = t[1..].trim();
            if let Some(&idx) = id_to_idx.get(id) {
                if signals[idx].transitions.len() < 4000 {
                    signals[idx].transitions.push((cur_time, val.to_string()));
                }
            }
        } else if let Some(rest) = t.strip_prefix('b').or_else(|| t.strip_prefix('B')) {
            let mut sp = rest.split_whitespace();
            if let (Some(val), Some(id)) = (sp.next(), sp.next()) {
                if let Some(&idx) = id_to_idx.get(id) {
                    if signals[idx].transitions.len() < 4000 {
                        signals[idx].transitions.push((cur_time, val.to_string()));
                    }
                }
            }
        }
    }
    kv.push(("TIMESCALE".into(), timescale));
    kv.push(("SIGNALS".into(), signals.len().to_string()));
    kv.push(("END TIME".into(), format!("#{}", cur_time)));
    cur_time.max(10)
}

fn parse_intel_hex(text: &str, blocks: &mut Vec<FirmwareBlock>, kv: &mut Vec<(String, String)>) {
    let mut upper_addr: u64 = 0;
    let mut total_bytes = 0usize;
    let mut records = 0usize;
    let mut cur_start: Option<u64> = None;
    let mut cur_end: u64 = 0;

    for line in text.lines() {
        let t = line.trim();
        let Some(hex) = t.strip_prefix(':') else { continue };
        if hex.len() < 10 {
            continue;
        }
        let Ok(cnt) = u8::from_str_radix(&hex[0..2], 16) else { continue };
        let Ok(addr) = u16::from_str_radix(&hex[2..6], 16) else { continue };
        let Ok(rtype) = u8::from_str_radix(&hex[6..8], 16) else { continue };
        records += 1;
        match rtype {
            0x00 => {
                let full = upper_addr + addr as u64;
                total_bytes += cnt as usize;
                match cur_start {
                    Some(_st) if full == cur_end => {
                        cur_end = full + cnt as u64;
                    }
                    Some(st) => {
                        blocks.push(FirmwareBlock {
                            addr: st,
                            len: (cur_end - st) as usize,
                            label: "FLASH DATA".into(),
                        });
                        cur_start = Some(full);
                        cur_end = full + cnt as u64;
                    }
                    None => {
                        cur_start = Some(full);
                        cur_end = full + cnt as u64;
                    }
                }
            }
            0x04 if hex.len() >= 12 => {
                if let Ok(hi) = u16::from_str_radix(&hex[8..12], 16) {
                    upper_addr = (hi as u64) << 16;
                }
            }
            0x01 => break,
            _ => {}
        }
    }
    if let Some(st) = cur_start {
        blocks.push(FirmwareBlock {
            addr: st,
            len: (cur_end - st) as usize,
            label: "FLASH DATA".into(),
        });
    }
    kv.push(("INTEL HEX RECORDS".into(), records.to_string()));
    kv.push(("PAYLOAD BYTES".into(), format!("{} B ({:.2} KB)", total_bytes, total_bytes as f64 / 1024.0)));
    kv.push(("MEMORY SEGMENTS".into(), blocks.len().to_string()));
}

fn parse_uf2(b: &[u8], blocks: &mut Vec<FirmwareBlock>, kv: &mut Vec<(String, String)>) {
    let n_blocks = b.len() / 512;
    let mut total_payload = 0usize;
    let mut family_id = 0u32;
    for i in 0..n_blocks.min(4096) {
        let off = i * 512;
        if b[off..off + 4] != [0x55, 0x46, 0x32, 0x0A] {
            continue;
        }
        let target_addr = u32::from_le_bytes(b[off + 12..off + 16].try_into().unwrap_or([0; 4])) as u64;
        let payload_sz = u32::from_le_bytes(b[off + 16..off + 20].try_into().unwrap_or([0; 4])) as usize;
        family_id = u32::from_le_bytes(b[off + 28..off + 32].try_into().unwrap_or([0; 4]));
        total_payload += payload_sz;
        if let Some(last) = blocks.last_mut() {
            if last.addr + last.len as u64 == target_addr {
                last.len += payload_sz;
                continue;
            }
        }
        blocks.push(FirmwareBlock {
            addr: target_addr,
            len: payload_sz,
            label: "UF2 BLOCK".into(),
        });
    }
    kv.push(("UF2 BLOCKS".into(), n_blocks.to_string()));
    kv.push(("FAMILY ID".into(), format!("0x{:08X}", family_id)));
    kv.push(("TOTAL PAYLOAD".into(), format!("{} B ({:.1} KB)", total_payload, total_payload as f64 / 1024.0)));
}

fn parse_cad_spice_summary(text: &str, kind: ElectronicsKind, kv: &mut Vec<(String, String)>) {
    let lines = text.lines().count();
    kv.push(("SOURCE LINES".into(), lines.to_string()));
    match kind {
        ElectronicsKind::PcbCad => {
            let footprints = text.matches("(footprint ").count() + text.matches("(module ").count();
            let symbols = text.matches("(symbol ").count();
            let nets = text.matches("(net ").count();
            let wires = text.matches("(wire ").count() + text.matches("(segment ").count();
            if footprints > 0 { kv.push(("FOOTPRINTS".into(), footprints.to_string())); }
            if symbols > 0 { kv.push(("SYMBOLS".into(), symbols.to_string())); }
            if nets > 0 { kv.push(("NETS".into(), nets.to_string())); }
            if wires > 0 { kv.push(("WIRES / SEGMENTS".into(), wires.to_string())); }
        }
        ElectronicsKind::Spice => {
            let subckts = text.lines().filter(|l| l.trim().to_ascii_lowercase().starts_with(".subckt")).count();
            let models = text.lines().filter(|l| l.trim().to_ascii_lowercase().starts_with(".model")).count();
            kv.push(("SUBCIRCUITS (.subckt)".into(), subckts.to_string()));
            kv.push(("MODELS (.model)".into(), models.to_string()));
        }
        ElectronicsKind::NetlistBom => {
            kv.push(("TYPE".into(), "Bill of Materials / Netlist".into()));
        }
        _ => {}
    }
}

pub fn render_electronics_viewer(ui: &mut Ui, state: &mut ElectronicsViewerState, p: &Palette) {
    let has_visual = !state.pcb_segments.is_empty()
        || !state.pcb_pads.is_empty()
        || !state.vcd_signals.is_empty()
        || !state.fw_blocks.is_empty();

    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(14, 8))
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if has_visual
                    && pill_button(ui, "VISUALIZER", state.tab == ElectronicsTab::Visual, p).clicked()
                {
                    state.tab = ElectronicsTab::Visual;
                }
                if pill_button(ui, "SUMMARY", state.tab == ElectronicsTab::Summary, p).clicked() {
                    state.tab = ElectronicsTab::Summary;
                }
                if pill_button(ui, "SOURCE", state.tab == ElectronicsTab::Source, p).clicked() {
                    state.tab = ElectronicsTab::Source;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if state.tab == ElectronicsTab::Visual
                        && (!state.pcb_segments.is_empty() || !state.pcb_pads.is_empty())
                    {
                        if pill_button(ui, "RESET VIEW", false, p).clicked() {
                            state.pcb_zoom = 1.0;
                            state.pcb_pan = Vec2::ZERO;
                        }
                    } else if state.tab == ElectronicsTab::Visual && !state.vcd_signals.is_empty() {
                        if pill_button(ui, "+", false, p).clicked() {
                            state.vcd_zoom = (state.vcd_zoom * 1.35).min(12.0);
                        }
                        if pill_button(ui, "-", false, p).clicked() {
                            state.vcd_zoom = (state.vcd_zoom / 1.35).max(0.5);
                        }
                    } else {
                        pill_search_bar(
                            ui,
                            &mut state.search_query,
                            "Filter source / signals...",
                            220.0,
                            false,
                            p,
                        );
                    }
                });
            });
        });

    match state.tab {
        ElectronicsTab::Visual => {
            if !state.pcb_segments.is_empty() || !state.pcb_pads.is_empty() {
                render_pcb_canvas(ui, state, p);
            } else if !state.vcd_signals.is_empty() {
                render_vcd_waveforms(ui, state, p);
            } else if !state.fw_blocks.is_empty() {
                render_firmware_map(ui, state, p);
            }
        }
        ElectronicsTab::Summary => {
            ScrollArea::vertical()
                .id_salt(("elec_sum", &state.path))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::viewers::text_common::handle_middle_or_alt_pan(ui);
                    egui::Frame::NONE
                        .inner_margin(Margin::symmetric(20, 14))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("ELECTRONICS / PCB / FIRMWARE SUMMARY")
                                    .monospace()
                                    .size(11.0)
                                    .strong()
                                    .color(p.accent),
                            );
                            ui.add_space(8.0);
                            egui::Grid::new(("elec_kv", &state.path))
                                .num_columns(2)
                                .spacing([20.0, 6.0])
                                .striped(true)
                                .show(ui, |ui| {
                                    for (k, v) in &state.summary_kv {
                                        ui.label(RichText::new(k).monospace().size(11.0).color(p.text_secondary));
                                        ui.label(RichText::new(v).monospace().size(11.5).color(p.text_primary));
                                        ui.end_row();
                                    }
                                });
                        });
                });
        }
        ElectronicsTab::Source => {
            let q = state.search_query.trim().to_ascii_lowercase();
            ScrollArea::both()
                .id_salt(("elec_src", &state.path))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::viewers::text_common::handle_middle_or_alt_pan(ui);
                    egui::Frame::NONE
                        .inner_margin(Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            for (i, line) in state.source_preview.lines().enumerate() {
                                if !q.is_empty() && !line.to_ascii_lowercase().contains(&q) {
                                    continue;
                                }
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("{:>4}", i + 1)).monospace().size(10.5).color(p.text_muted));
                                    ui.label(RichText::new(line).monospace().size(11.0).color(p.text_primary));
                                });
                            }
                        });
                });
        }
    }
}

fn render_pcb_canvas(ui: &mut Ui, state: &mut ElectronicsViewerState, p: &Palette) {
    let avail = ui.available_size();
    let (rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
    if resp.hovered() {
        let wheel = ui.ctx().input(|i| i.raw_scroll_delta.y);
        if wheel.abs() > 0.1 {
            let factor = if wheel > 0.0 { 1.12 } else { 0.89 };
            state.pcb_zoom = (state.pcb_zoom * factor).clamp(0.25, 25.0);
        }
    }
    if resp.dragged() {
        state.pcb_pan += resp.drag_delta();
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, p.bg_canvas);

    // Compute bounding box
    let (mut min_x, mut max_x) = (f64::MAX, f64::MIN);
    let (mut min_y, mut max_y) = (f64::MAX, f64::MIN);
    for s in &state.pcb_segments {
        min_x = min_x.min(s.x0).min(s.x1);
        max_x = max_x.max(s.x0).max(s.x1);
        min_y = min_y.min(s.y0).min(s.y1);
        max_y = max_y.max(s.y0).max(s.y1);
    }
    for pad in &state.pcb_pads {
        min_x = min_x.min(pad.x);
        max_x = max_x.max(pad.x);
        min_y = min_y.min(pad.y);
        max_y = max_y.max(pad.y);
    }
    let dx = (max_x - min_x).max(1e-4);
    let dy = (max_y - min_y).max(1e-4);
    let inner = rect.shrink(36.0);
    let base_scale = (inner.width() as f64 / dx).min(inner.height() as f64 / dy);
    let scale = base_scale * state.pcb_zoom as f64;
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;

    let to_screen = |x: f64, y: f64| -> Pos2 {
        Pos2::new(
            rect.center().x + ((x - cx) * scale) as f32 + state.pcb_pan.x,
            rect.center().y - ((y - cy) * scale) as f32 + state.pcb_pan.y,
        )
    };

    // Copper traces
    let trace_stroke = Stroke::new((1.6 * state.pcb_zoom.sqrt()).clamp(1.0, 5.0), p.accent);
    for s in &state.pcb_segments {
        painter.line_segment([to_screen(s.x0, s.y0), to_screen(s.x1, s.y1)], trace_stroke);
    }
    // Pads & drill hits
    let pad_r = (3.2 * state.pcb_zoom.sqrt()).clamp(2.0, 9.0);
    for pad in &state.pcb_pads {
        let pos = to_screen(pad.x, pad.y);
        if pad.is_drill {
            painter.circle_stroke(pos, pad_r, Stroke::new(1.4_f32, p.accent));
            painter.circle_filled(pos, pad_r * 0.45, p.text_primary);
        } else {
            painter.circle_filled(pos, pad_r, p.accent);
            painter.circle_stroke(pos, pad_r, Stroke::new(1.0_f32, p.text_primary));
        }
    }

    // Subtle HUD badge
    painter.text(
        Pos2::new(rect.left() + 14.0, rect.bottom() - 14.0),
        egui::Align2::LEFT_BOTTOM,
        format!(
            "PCB 2D VIEW · {} TRACES · {} PADS/DRILLS · ZOOM {:.0}% · DRAG TO PAN / SCROLL TO ZOOM",
            state.pcb_segments.len(),
            state.pcb_pads.len(),
            state.pcb_zoom * 100.0
        ),
        FontId::monospace(10.0),
        p.text_muted,
    );
}

fn render_vcd_waveforms(ui: &mut Ui, state: &mut ElectronicsViewerState, p: &Palette) {
    let label_w = 150.0;
    let wave_w = (ui.available_width() - label_w - 40.0).max(400.0) * state.vcd_zoom;
    let row_h = 38.0;
    let max_t = state.vcd_max_time.max(1) as f64;

    ScrollArea::both()
        .id_salt(("vcd_wave_scroll", &state.path))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    for sig in &state.vcd_signals {
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(label_w + wave_w, row_h),
                            Sense::hover(),
                        );
                        let painter = ui.painter();
                        painter.rect_filled(rect, CornerRadius::same(4), p.bg_surface);
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(4),
                            Stroke::new(0.8_f32, p.border_subtle),
                            StrokeKind::Inside,
                        );
                        painter.text(
                            Pos2::new(rect.left() + 10.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            format!("{} [{}]", sig.name, sig.width),
                            FontId::monospace(10.5),
                            p.text_primary,
                        );

                        let wave_left = rect.left() + label_w;
                        let hi_y = rect.top() + 8.0;
                        let lo_y = rect.bottom() - 8.0;
                        let mid_y = rect.center().y;
                        let mut cur_y = lo_y;
                        let mut cur_x = wave_left;

                        for (t, val) in &sig.transitions {
                            let nx = wave_left + (*t as f64 / max_t) as f32 * wave_w;
                            let ny = match val.as_str() {
                                "1" => hi_y,
                                "0" => lo_y,
                                _ => mid_y,
                            };
                            painter.line_segment([Pos2::new(cur_x, cur_y), Pos2::new(nx, cur_y)], Stroke::new(1.6_f32, p.accent));
                            if (ny - cur_y).abs() > 0.5 {
                                painter.line_segment([Pos2::new(nx, cur_y), Pos2::new(nx, ny)], Stroke::new(1.6_f32, p.accent));
                            }
                            cur_x = nx;
                            cur_y = ny;
                        }
                        painter.line_segment(
                            [Pos2::new(cur_x, cur_y), Pos2::new(wave_left + wave_w, cur_y)],
                            Stroke::new(1.6_f32, p.accent),
                        );
                        ui.add_space(4.0);
                    }
                });
        });
}

fn render_firmware_map(ui: &mut Ui, state: &mut ElectronicsViewerState, p: &Palette) {
    ScrollArea::vertical()
        .id_salt(("fw_map_scroll", &state.path))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("FLASH MEMORY MAP ({} SEGMENTS)", state.fw_blocks.len()))
                            .monospace()
                            .size(11.0)
                            .strong()
                            .color(p.accent),
                    );
                    ui.add_space(10.0);
                    let max_len = state.fw_blocks.iter().map(|b| b.len).max().unwrap_or(1).max(1) as f32;
                    for blk in state.fw_blocks.iter().take(256) {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("0x{:08X} .. 0x{:08X}", blk.addr, blk.addr + blk.len as u64))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.accent),
                            );
                            let frac = (blk.len as f32 / max_len).clamp(0.06, 1.0);
                            let bar_w = 240.0 * frac;
                            let (brect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 14.0), Sense::hover());
                            ui.painter().rect_filled(brect, CornerRadius::same(4), p.accent);
                            ui.label(
                                RichText::new(format!("{} B ({})", blk.len, blk.label))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.text_primary),
                            );
                        });
                        ui.add_space(4.0);
                    }
                });
        });
}

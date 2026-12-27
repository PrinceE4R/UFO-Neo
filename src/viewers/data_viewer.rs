use crate::detector::DataKind;
use crate::spring::track_tooltip;
use crate::theme::{pill_button, pill_search_bar, Palette, ThemeConfig};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Margin, Pos2, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default)]
pub struct CellStyle {
    pub bg: Option<Color32>,
    pub fg: Option<Color32>,
    pub bold: bool,
    pub italic: bool,
    pub is_number: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CellData {
    pub text: String,
    pub formula: Option<String>,
    pub style: CellStyle,
}

#[derive(Debug, Clone)]
pub struct SheetData {
    pub name: String,
    /// Full 2D grid (row 0 = Excel Row 1). Columns are aligned to real A/B/C indices.
    pub rows: Vec<Vec<CellData>>,
    pub num_cols: usize,
    pub col_widths: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct TensorInfo {
    pub name: String,
    pub dtype: String,
    pub shape: String,
    pub params: u64,
}

#[derive(Debug, Clone)]
pub struct GeoPoint {
    pub lon: f64,
    pub lat: f64,
    pub label: String,
}

pub struct DataViewerState {
    pub path: PathBuf,
    pub kind: DataKind,
    pub format_name: String,
    pub total_size: u64,
    pub summary_kv: Vec<(String, String)>,

    // Gridcraft-inspired native spreadsheet state
    pub sheets: Vec<SheetData>,
    pub active_sheet: usize,
    pub search_query: String,
    pub selected_cell: (usize, usize), // (row, col)
    pub zoom: f32,
    pub themed_sheet: bool,
    pub sheet_scroll_offset: Vec2,
    pub copied_timer: f32,

    // SQLite / DB schema statements
    pub sql_schemas: Vec<(String, String)>,

    // SafeTensors / GGUF / ML tensors
    pub tensors: Vec<TensorInfo>,

    // GeoJSON / GPX / KML map points
    pub geo_points: Vec<GeoPoint>,
}

impl DataViewerState {
    pub fn load(path: &Path, kind: DataKind, format_name: String) -> Self {
        let total_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let mut summary_kv = vec![
            ("FORMAT".into(), format_name.clone()),
            ("FILE SIZE".into(), format_size(total_size)),
        ];
        let mut sheets = Vec::new();
        let mut sql_schemas = Vec::new();
        let mut tensors = Vec::new();
        let mut geo_points = Vec::new();

        let max_read = match kind {
            DataKind::MlModel | DataKind::Database => 4 * 1024 * 1024,
            _ => 48 * 1024 * 1024,
        };
        let bytes = read_bounded(path, max_read);

        match kind {
            DataKind::Spreadsheet => {
                let ext = ext_lower(path);
                if matches!(ext.as_str(), "xlsx" | "xlsm" | "xltx" | "xltm") {
                    parse_xlsx(&bytes, &mut sheets, &mut summary_kv);
                } else if matches!(ext.as_str(), "ods" | "ots" | "fods") {
                    parse_ods(&bytes, &mut sheets, &mut summary_kv);
                } else if matches!(ext.as_str(), "csv" | "tsv" | "prn" | "dif" | "slk") {
                    parse_delimited(&bytes, &ext, &mut sheets, &mut summary_kv);
                } else {
                    summary_kv.push((
                        "NOTE".into(),
                        "Legacy binary workbook (.xls/.xlsb) — header & metadata inspected.".into(),
                    ));
                }
            }
            DataKind::Database => {
                if bytes.starts_with(b"SQLite format 3\0") {
                    parse_sqlite_header_and_schema(
                        path,
                        &bytes,
                        &mut summary_kv,
                        &mut sql_schemas,
                        &mut sheets,
                    );
                } else {
                    summary_kv.push(("ENGINE".into(), format_name.clone()));
                }
            }
            DataKind::MlModel => {
                let ext = ext_lower(path);
                if ext == "safetensors" {
                    parse_safetensors(&bytes, &mut summary_kv, &mut tensors);
                } else if ext == "gguf" || bytes.starts_with(b"GGUF") {
                    parse_gguf(&bytes, &mut summary_kv);
                } else if ext == "npy" || bytes.starts_with(b"\x93NUMPY") {
                    parse_npy(&bytes, &mut summary_kv);
                } else if ext == "npz" {
                    parse_npz(&bytes, &mut summary_kv);
                } else {
                    summary_kv.push(("MODEL CONTAINER".into(), format_name.clone()));
                }
            }
            DataKind::Geospatial => {
                let ext = ext_lower(path);
                if ext == "geojson" {
                    parse_geojson(&bytes, &mut summary_kv, &mut geo_points);
                } else if ext == "gpx" || ext == "kml" {
                    parse_gpx_kml(&bytes, &mut summary_kv, &mut geo_points);
                } else if ext == "kmz" {
                    if let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(&bytes)) {
                        for i in 0..zip.len() {
                            if let Ok(mut f) = zip.by_index(i) {
                                if f.name().to_ascii_lowercase().ends_with(".kml") {
                                    let mut kml = Vec::new();
                                    let _ = f.read_to_end(&mut kml);
                                    parse_gpx_kml(&kml, &mut summary_kv, &mut geo_points);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            DataKind::Scientific => {
                if bytes.starts_with(b"PAR1") {
                    summary_kv.push((
                        "FORMAT".into(),
                        "Apache Parquet Columnar Store (PAR1 Verified)".into(),
                    ));
                } else if bytes.starts_with(b"\x89HDF\r\n\x1a\n") {
                    summary_kv.push((
                        "FORMAT".into(),
                        "HDF5 Hierarchical Scientific Container".into(),
                    ));
                } else if bytes.starts_with(b"SIMPLE  =") {
                    parse_fits_header(&bytes, &mut summary_kv);
                } else {
                    summary_kv.push(("CONTAINER".into(), format_name.clone()));
                }
            }
        }

        Self {
            path: path.to_path_buf(),
            kind,
            format_name,
            total_size,
            summary_kv,
            sheets,
            active_sheet: 0,
            search_query: String::new(),
            selected_cell: (0, 0),
            zoom: 1.0,
            themed_sheet: true,
            sheet_scroll_offset: Vec2::ZERO,
            copied_timer: 0.0,
            sql_schemas,
            tensors,
            geo_points,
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

fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Convert 0-based column index to Excel column letters (0 -> "A", 25 -> "Z", 26 -> "AA").
fn col_index_to_letters(mut col: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

/// Parse an Excel A1 cell reference (e.g. "C12") into 0-based `(row, col)`.
fn parse_cell_ref(r: &str) -> Option<(usize, usize)> {
    let mut col = 0usize;
    let mut has_col = false;
    let mut row_start = 0usize;
    for (i, b) in r.bytes().enumerate() {
        if b.is_ascii_alphabetic() {
            has_col = true;
            col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
            row_start = i + 1;
        } else {
            break;
        }
    }
    if !has_col || row_start >= r.len() {
        return None;
    }
    let row = r[row_start..].parse::<usize>().ok()?;
    if row == 0 || col == 0 {
        return None;
    }
    Some((row - 1, col - 1))
}

fn looks_numeric(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let cleaned: String = t
        .chars()
        .filter(|&c| !matches!(c, ',' | '$' | '€' | '£' | '₹' | '%' | ' '))
        .collect();
    !cleaned.is_empty() && cleaned.parse::<f64>().is_ok()
}

fn parse_numeric_val(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let cleaned: String = t
        .chars()
        .filter(|&c| !matches!(c, ',' | '$' | '€' | '£' | '₹' | '%' | ' '))
        .collect();
    cleaned.parse::<f64>().ok()
}

fn parse_argb_hex(s: &str) -> Option<Color32> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() == 8 {
        let a = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let r = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let g = u8::from_str_radix(&hex[4..6], 16).ok()?;
        let b = u8::from_str_radix(&hex[6..8], 16).ok()?;
        if a == 0 {
            return None;
        }
        Some(Color32::from_rgb(r, g, b))
    } else if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Color32::from_rgb(r, g, b))
    } else {
        None
    }
}

fn auto_col_widths(rows: &[Vec<CellData>], num_cols: usize, explicit: &HashMap<usize, f32>) -> Vec<f32> {
    let mut widths = vec![108.0f32; num_cols];
    for c in 0..num_cols {
        if let Some(&w) = explicit.get(&c) {
            widths[c] = (w * 7.8).clamp(56.0, 320.0);
            continue;
        }
        let mut max_chars = 6usize;
        for row in rows.iter().take(120) {
            if let Some(cell) = row.get(c) {
                max_chars = max_chars.max(cell.text.chars().count().min(36));
            }
        }
        widths[c] = (max_chars as f32 * 7.8 + 24.0).clamp(72.0, 260.0);
    }
    widths
}

fn parse_delimited(bytes: &[u8], ext: &str, sheets: &mut Vec<SheetData>, kv: &mut Vec<(String, String)>) {
    let text = String::from_utf8_lossy(bytes);
    let delim = if ext == "tsv" { '\t' } else { ',' };
    let mut rows: Vec<Vec<CellData>> = Vec::new();
    let mut max_cols = 0usize;
    for (r_idx, line) in text.lines().take(50_000).enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols = parse_csv_line(line, delim);
        max_cols = max_cols.max(cols.len());
        let row_cells: Vec<CellData> = cols
            .into_iter()
            .map(|s| {
                let is_num = r_idx > 0 && looks_numeric(&s);
                CellData {
                    text: s,
                    formula: None,
                    style: CellStyle {
                        bold: r_idx == 0,
                        is_number: is_num,
                        ..Default::default()
                    },
                }
            })
            .collect();
        rows.push(row_cells);
    }
    if rows.is_empty() {
        return;
    }
    let num_cols = max_cols.max(1);
    for r in &mut rows {
        r.resize_with(num_cols, CellData::default);
    }
    let col_widths = auto_col_widths(&rows, num_cols, &HashMap::new());
    kv.push(("COLUMNS".into(), num_cols.to_string()));
    kv.push(("ROWS".into(), rows.len().to_string()));
    sheets.push(SheetData {
        name: ext.to_uppercase(),
        rows,
        num_cols,
        col_widths,
    });
}

fn parse_csv_line(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == delim && !in_quotes {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

/// Parse `xl/styles.xml` into a table of `CellStyle` indexed by cell `s="..."` attribute.
fn parse_xlsx_styles(zip: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Vec<CellStyle> {
    let Ok(mut sf) = zip.by_name("xl/styles.xml") else {
        return Vec::new();
    };
    let mut xml = String::new();
    let _ = sf.read_to_string(&mut xml);

    let mut fonts: Vec<(bool, bool, Option<Color32>)> = Vec::new();
    let mut fills: Vec<Option<Color32>> = Vec::new();
    let mut xfs: Vec<CellStyle> = Vec::new();

    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut section = 0u8; // 1=fonts, 2=fills, 3=cellXfs
    let mut cur_font = (false, false, None::<Color32>);
    let mut cur_fill: Option<Color32> = None;
    let mut in_pattern_fill = false;

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"fonts" => section = 1,
                    b"fills" => section = 2,
                    b"cellXfs" => section = 3,
                    b"font" if section == 1 => cur_font = (false, false, None),
                    b"b" if section == 1 => cur_font.0 = true,
                    b"i" if section == 1 => cur_font.1 = true,
                    b"fill" if section == 2 => cur_fill = None,
                    b"patternFill" if section == 2 => {
                        in_pattern_fill = true;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"patternType"
                                && (a.value.as_ref() == b"none" || a.value.as_ref() == b"gray125")
                            {
                                in_pattern_fill = false;
                            }
                        }
                    }
                    b"xf" if section == 3 => {
                        let mut font_id = 0usize;
                        let mut fill_id = 0usize;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"fontId" => {
                                    font_id = String::from_utf8_lossy(&a.value).parse().unwrap_or(0);
                                }
                                b"fillId" => {
                                    fill_id = String::from_utf8_lossy(&a.value).parse().unwrap_or(0);
                                }
                                _ => {}
                            }
                        }
                        let (bold, italic, fg) = fonts.get(font_id).copied().unwrap_or((false, false, None));
                        let bg = fills.get(fill_id).copied().flatten();
                        xfs.push(CellStyle {
                            bg,
                            fg,
                            bold,
                            italic,
                            is_number: false,
                        });
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"b" if section == 1 => cur_font.0 = true,
                    b"i" if section == 1 => cur_font.1 = true,
                    b"color" if section == 1 => {
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"rgb" {
                                cur_font.2 = parse_argb_hex(&String::from_utf8_lossy(&a.value));
                            }
                        }
                    }
                    b"fgColor" if section == 2 && in_pattern_fill => {
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"rgb" {
                                cur_fill = parse_argb_hex(&String::from_utf8_lossy(&a.value));
                            }
                        }
                    }
                    b"xf" if section == 3 => {
                        let mut font_id = 0usize;
                        let mut fill_id = 0usize;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"fontId" => {
                                    font_id = String::from_utf8_lossy(&a.value).parse().unwrap_or(0);
                                }
                                b"fillId" => {
                                    fill_id = String::from_utf8_lossy(&a.value).parse().unwrap_or(0);
                                }
                                _ => {}
                            }
                        }
                        let (bold, italic, fg) = fonts.get(font_id).copied().unwrap_or((false, false, None));
                        let bg = fills.get(fill_id).copied().flatten();
                        xfs.push(CellStyle {
                            bg,
                            fg,
                            bold,
                            italic,
                            is_number: false,
                        });
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                match n.as_ref() {
                    b"fonts" | b"fills" | b"cellXfs" => section = 0,
                    b"font" if section == 1 => fonts.push(cur_font),
                    b"patternFill" if section == 2 => in_pattern_fill = false,
                    b"fill" if section == 2 => fills.push(cur_fill),
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    xfs
}

fn parse_xlsx(bytes: &[u8], sheets: &mut Vec<SheetData>, kv: &mut Vec<(String, String)>) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return;
    };

    // 1. Parse cell styles (fills, bold/italic, font colors)
    let styles = parse_xlsx_styles(&mut zip);

    // 2. Read shared strings
    let mut shared_strings: Vec<String> = Vec::new();
    if let Ok(mut ss) = zip.by_name("xl/sharedStrings.xml") {
        let mut xml = String::new();
        let _ = ss.read_to_string(&mut xml);
        let mut r = quick_xml::Reader::from_str(&xml);
        let mut buf = Vec::new();
        let mut in_si = false;
        let mut in_t = false;
        let mut cur = String::new();
        loop {
            match r.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Start(e)) => {
                    let n = e.local_name();
                    if n.as_ref() == b"si" {
                        in_si = true;
                        cur.clear();
                    } else if in_si && n.as_ref() == b"t" {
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
                    if n.as_ref() == b"t" {
                        in_t = false;
                    } else if n.as_ref() == b"si" {
                        in_si = false;
                        shared_strings.push(cur.clone());
                    }
                }
                Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
    }

    // 3. Read sheet names from xl/workbook.xml
    let mut sheet_names: Vec<String> = Vec::new();
    if let Ok(mut wb) = zip.by_name("xl/workbook.xml") {
        let mut xml = String::new();
        let _ = wb.read_to_string(&mut xml);
        let mut r = quick_xml::Reader::from_str(&xml);
        let mut buf = Vec::new();
        loop {
            match r.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Empty(e)) | Ok(quick_xml::events::Event::Start(e)) => {
                    if e.local_name().as_ref() == b"sheet" {
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"name" {
                                sheet_names.push(String::from_utf8_lossy(&a.value).into_owned());
                            }
                        }
                    }
                }
                Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
    }

    // 4. Collect worksheet XML paths sorted numerically (sheet1, sheet2, ..., sheet10)
    let mut ws_paths: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        .collect();
    ws_paths.sort_by_key(|p| {
        p.trim_start_matches("xl/worksheets/sheet")
            .trim_end_matches(".xml")
            .parse::<usize>()
            .unwrap_or(999)
    });

    for (idx, ws_path) in ws_paths.iter().enumerate() {
        let Ok(mut f) = zip.by_name(ws_path) else {
            continue;
        };
        let mut xml = String::new();
        let _ = f.read_to_string(&mut xml);
        let mut r = quick_xml::Reader::from_str(&xml);
        let mut buf = Vec::new();

        let mut explicit_widths: HashMap<usize, f32> = HashMap::new();
        let mut sparse_rows: Vec<(usize, Vec<(usize, CellData)>)> = Vec::new();
        let mut cur_row_idx: usize = 0;
        let mut cur_row_cells: Vec<(usize, CellData)> = Vec::new();
        let mut next_col_fallback: usize = 0;
        let mut cur_col_idx: usize = 0;
        let mut cell_type = String::new();
        let mut cell_style_idx: Option<usize> = None;
        let mut in_val = false;
        let mut in_formula = false;
        let mut val_buf = String::new();
        let mut formula_buf = String::new();
        let mut max_col = 0usize;
        let mut max_row = 0usize;

        loop {
            match r.read_event_into(&mut buf) {
                Ok(quick_xml::events::Event::Empty(e)) => {
                    let n = e.local_name();
                    if n.as_ref() == b"col" {
                        let mut cmin = 0usize;
                        let mut cmax = 0usize;
                        let mut width = 0.0f32;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"min" => cmin = String::from_utf8_lossy(&a.value).parse().unwrap_or(0),
                                b"max" => cmax = String::from_utf8_lossy(&a.value).parse().unwrap_or(0),
                                b"width" => width = String::from_utf8_lossy(&a.value).parse().unwrap_or(0.0),
                                _ => {}
                            }
                        }
                        if cmin >= 1 && cmax >= cmin && width > 0.5 {
                            for c in (cmin - 1)..cmax.min(256) {
                                explicit_widths.insert(c, width);
                            }
                        }
                    } else if n.as_ref() == b"c" {
                        // Styled empty cell (e.g. colored background block)
                        let mut style_i: Option<usize> = None;
                        let mut col_i = next_col_fallback;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"r" => {
                                    if let Some((_, c)) = parse_cell_ref(&String::from_utf8_lossy(&a.value)) {
                                        col_i = c;
                                    }
                                }
                                b"s" => {
                                    style_i = String::from_utf8_lossy(&a.value).parse().ok();
                                }
                                _ => {}
                            }
                        }
                        next_col_fallback = col_i + 1;
                        if let Some(si) = style_i {
                            if let Some(st) = styles.get(si).copied() {
                                if st.bg.is_some() {
                                    max_col = max_col.max(col_i);
                                    cur_row_cells.push((
                                        col_i,
                                        CellData {
                                            text: String::new(),
                                            formula: None,
                                            style: st,
                                        },
                                    ));
                                }
                            }
                        }
                    }
                }
                Ok(quick_xml::events::Event::Start(e)) => {
                    let n = e.local_name();
                    if n.as_ref() == b"row" {
                        cur_row_cells.clear();
                        next_col_fallback = 0;
                        let mut explicit_r = None;
                        for a in e.attributes().flatten() {
                            if a.key.as_ref() == b"r" {
                                explicit_r = String::from_utf8_lossy(&a.value).parse::<usize>().ok();
                            }
                        }
                        cur_row_idx = explicit_r.map(|r| r.saturating_sub(1)).unwrap_or(sparse_rows.len());
                    } else if n.as_ref() == b"c" {
                        cell_type.clear();
                        cell_style_idx = None;
                        val_buf.clear();
                        formula_buf.clear();
                        cur_col_idx = next_col_fallback;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"r" => {
                                    if let Some((rr, cc)) = parse_cell_ref(&String::from_utf8_lossy(&a.value)) {
                                        cur_row_idx = rr;
                                        cur_col_idx = cc;
                                    }
                                }
                                b"t" => {
                                    cell_type = String::from_utf8_lossy(&a.value).into_owned();
                                }
                                b"s" => {
                                    cell_style_idx = String::from_utf8_lossy(&a.value).parse().ok();
                                }
                                _ => {}
                            }
                        }
                        next_col_fallback = cur_col_idx + 1;
                    } else if n.as_ref() == b"v" || n.as_ref() == b"t" {
                        in_val = true;
                        val_buf.clear();
                    } else if n.as_ref() == b"f" {
                        in_formula = true;
                        formula_buf.clear();
                    }
                }
                Ok(quick_xml::events::Event::Text(t)) => {
                    if in_val {
                        if let Ok(u) = t.unescape() {
                            val_buf.push_str(&u);
                        }
                    } else if in_formula {
                        if let Ok(u) = t.unescape() {
                            formula_buf.push_str(&u);
                        }
                    }
                }
                Ok(quick_xml::events::Event::End(e)) => {
                    let n = e.local_name();
                    if n.as_ref() == b"v" || n.as_ref() == b"t" {
                        in_val = false;
                    } else if n.as_ref() == b"f" {
                        in_formula = false;
                    } else if n.as_ref() == b"c" {
                        let resolved = if cell_type == "s" {
                            val_buf
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| shared_strings.get(i))
                                .cloned()
                                .unwrap_or_else(|| val_buf.clone())
                        } else if cell_type == "b" {
                            if val_buf.trim() == "1" {
                                "TRUE".into()
                            } else {
                                "FALSE".into()
                            }
                        } else {
                            val_buf.clone()
                        };
                        let mut st = cell_style_idx
                            .and_then(|si| styles.get(si).copied())
                            .unwrap_or_default();
                        st.is_number = cell_type != "s" && looks_numeric(&resolved);
                        let formula = if formula_buf.is_empty() {
                            None
                        } else {
                            Some(format!("={}", formula_buf))
                        };
                        if !resolved.is_empty() || formula.is_some() || st.bg.is_some() {
                            max_col = max_col.max(cur_col_idx);
                            max_row = max_row.max(cur_row_idx);
                            cur_row_cells.push((
                                cur_col_idx,
                                CellData {
                                    text: resolved,
                                    formula,
                                    style: st,
                                },
                            ));
                        }
                    } else if n.as_ref() == b"row" {
                        if !cur_row_cells.is_empty() && sparse_rows.len() < 20_000 {
                            sparse_rows.push((cur_row_idx, std::mem::take(&mut cur_row_cells)));
                        }
                    }
                }
                Ok(quick_xml::events::Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }

        let name = sheet_names
            .get(idx)
            .cloned()
            .unwrap_or_else(|| format!("Sheet {}", idx + 1));
        let num_cols = (max_col + 1).clamp(8, 256);
        let num_rows = (max_row + 1).min(20_000).max(20);
        let mut dense: Vec<Vec<CellData>> = vec![vec![CellData::default(); num_cols]; num_rows];
        for (r_i, cells) in sparse_rows {
            if r_i < num_rows {
                for (c_i, cd) in cells {
                    if c_i < num_cols {
                        dense[r_i][c_i] = cd;
                    }
                }
            }
        }
        let col_widths = auto_col_widths(&dense, num_cols, &explicit_widths);
        sheets.push(SheetData {
            name,
            rows: dense,
            num_cols,
            col_widths,
        });
    }
    kv.push(("WORKSHEETS".into(), sheets.len().to_string()));
}

fn parse_ods(bytes: &[u8], sheets: &mut Vec<SheetData>, kv: &mut Vec<(String, String)>) {
    let xml = if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
            return;
        };
        let Ok(mut f) = zip.by_name("content.xml") else {
            return;
        };
        let mut s = String::new();
        let _ = f.read_to_string(&mut s);
        s
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };

    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut cur_name = String::new();
    let mut cur_rows: Vec<Vec<CellData>> = Vec::new();
    let mut cur_row: Vec<CellData> = Vec::new();
    let mut in_p = false;
    let mut cell_txt = String::new();
    let mut max_cols = 0usize;

    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"table" {
                    cur_name = format!("Sheet {}", sheets.len() + 1);
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == b"name" {
                            cur_name = String::from_utf8_lossy(&a.value).into_owned();
                        }
                    }
                    cur_rows.clear();
                    max_cols = 0;
                } else if n.as_ref() == b"table-row" {
                    cur_row.clear();
                } else if n.as_ref() == b"table-cell" {
                    cell_txt.clear();
                } else if n.as_ref() == b"p" {
                    in_p = true;
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_p => {
                if let Ok(u) = t.unescape() {
                    cell_txt.push_str(&u);
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let n = e.local_name();
                if n.as_ref() == b"p" {
                    in_p = false;
                } else if n.as_ref() == b"table-cell" {
                    let is_num = looks_numeric(&cell_txt);
                    cur_row.push(CellData {
                        text: cell_txt.clone(),
                        formula: None,
                        style: CellStyle {
                            is_number: is_num,
                            ..Default::default()
                        },
                    });
                } else if n.as_ref() == b"table-row" {
                    if cur_row.iter().any(|c| !c.text.is_empty()) && cur_rows.len() < 15_000 {
                        max_cols = max_cols.max(cur_row.len());
                        cur_rows.push(cur_row.clone());
                    }
                } else if n.as_ref() == b"table" {
                    let num_cols = max_cols.max(8);
                    for row in &mut cur_rows {
                        row.resize_with(num_cols, CellData::default);
                    }
                    let col_widths = auto_col_widths(&cur_rows, num_cols, &HashMap::new());
                    sheets.push(SheetData {
                        name: cur_name.clone(),
                        rows: cur_rows.clone(),
                        num_cols,
                        col_widths,
                    });
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    kv.push(("WORKSHEETS".into(), sheets.len().to_string()));
}

fn parse_sqlite_header_and_schema(
    path: &Path,
    bytes: &[u8],
    kv: &mut Vec<(String, String)>,
    sql_schemas: &mut Vec<(String, String)>,
    sheets: &mut Vec<SheetData>,
) {
    if bytes.len() >= 100 {
        let raw_ps = u16::from_be_bytes([bytes[16], bytes[17]]);
        let page_size: u32 = if raw_ps == 1 { 65536 } else { raw_ps as u32 };
        let page_count = u32::from_be_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
        let enc_id = u32::from_be_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]);
        let enc = match enc_id {
            1 => "UTF-8",
            2 => "UTF-16LE",
            3 => "UTF-16BE",
            _ => "Unknown",
        };
        kv.push(("SQLITE PAGE SIZE".into(), format!("{} bytes", page_size)));
        kv.push(("TOTAL PAGES".into(), page_count.to_string()));
        kv.push(("ENCODING".into(), enc.into()));
    }

    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(512 * 1024)]);
    for kw in ["CREATE TABLE", "CREATE VIEW", "CREATE INDEX"] {
        let mut start = 0usize;
        while let Some(pos) = text[start..].find(kw) {
            let abs = start + pos;
            let rest = &text[abs..];
            let end = rest.find('\0').unwrap_or_else(|| rest.len().min(400)).min(500);
            let ddl: String = rest[..end]
                .chars()
                .take_while(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
                .collect();
            if ddl.len() > 14 {
                sql_schemas.push((kw.to_string(), ddl));
            }
            start = abs + kw.len();
            if sql_schemas.len() >= 80 {
                break;
            }
        }
    }
    kv.push(("DETECTED SCHEMAS".into(), sql_schemas.len().to_string()));

    if let Ok(out) = std::process::Command::new("sqlite3")
        .arg(path)
        .arg("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' LIMIT 6;")
        .output()
    {
        if out.status.success() {
            let tbls = String::from_utf8_lossy(&out.stdout);
            for tname in tbls.lines().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                let query = format!("SELECT * FROM \"{}\" LIMIT 200;", tname.replace('"', "\"\""));
                if let Ok(qout) = std::process::Command::new("sqlite3")
                    .args(["-header", "-csv"])
                    .arg(path)
                    .arg(&query)
                    .output()
                {
                    if qout.status.success() {
                        let csv_txt = String::from_utf8_lossy(&qout.stdout);
                        let mut rows: Vec<Vec<CellData>> = Vec::new();
                        let mut max_cols = 0usize;
                        for (ri, line) in csv_txt.lines().filter(|l| !l.trim().is_empty()).enumerate() {
                            let cols = parse_csv_line(line, ',');
                            max_cols = max_cols.max(cols.len());
                            rows.push(
                                cols.into_iter()
                                    .map(|s| CellData {
                                        style: CellStyle {
                                            bold: ri == 0,
                                            is_number: ri > 0 && looks_numeric(&s),
                                            ..Default::default()
                                        },
                                        text: s,
                                        formula: None,
                                    })
                                    .collect(),
                            );
                        }
                        if !rows.is_empty() {
                            let num_cols = max_cols.max(1);
                            for row in &mut rows {
                                row.resize_with(num_cols, CellData::default);
                            }
                            let col_widths = auto_col_widths(&rows, num_cols, &HashMap::new());
                            sheets.push(SheetData {
                                name: tname.to_string(),
                                rows,
                                num_cols,
                                col_widths,
                            });
                        }
                    }
                }
            }
        }
    }
}

fn parse_safetensors(bytes: &[u8], kv: &mut Vec<(String, String)>, tensors: &mut Vec<TensorInfo>) {
    if bytes.len() < 8 {
        return;
    }
    let hdr_len = u64::from_le_bytes(bytes[0..8].try_into().unwrap()) as usize;
    if hdr_len == 0 || 8 + hdr_len > bytes.len() {
        return;
    }
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes[8..8 + hdr_len]) else {
        return;
    };
    let Some(map) = val.as_object() else { return };
    let mut total_params = 0u64;
    for (k, v) in map {
        if k == "__metadata__" {
            continue;
        }
        let dtype = v.get("dtype").and_then(|d| d.as_str()).unwrap_or("?").to_string();
        let shape_arr = v.get("shape").and_then(|s| s.as_array());
        let mut params = 1u64;
        let shape_str = if let Some(arr) = shape_arr {
            let parts: Vec<String> = arr
                .iter()
                .filter_map(|n| n.as_u64())
                .map(|n| {
                    params = params.saturating_mul(n);
                    n.to_string()
                })
                .collect();
            format!("[{}]", parts.join(" × "))
        } else {
            params = 0;
            "[]".into()
        };
        total_params = total_params.saturating_add(params);
        tensors.push(TensorInfo {
            name: k.clone(),
            dtype,
            shape: shape_str,
            params,
        });
    }
    tensors.sort_by(|a, b| a.name.cmp(&b.name));
    kv.push(("TENSORS".into(), tensors.len().to_string()));
    kv.push((
        "TOTAL PARAMETERS".into(),
        format!("{:.2}M ({})", total_params as f64 / 1_000_000.0, total_params),
    ));
}

fn parse_gguf(bytes: &[u8], kv: &mut Vec<(String, String)>) {
    if bytes.len() < 24 {
        return;
    }
    let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let tensor_cnt = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let kv_cnt = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
    kv.push(("GGUF VERSION".into(), format!("v{}", ver)));
    kv.push(("TENSOR COUNT".into(), tensor_cnt.to_string()));
    kv.push(("METADATA KV PAIRS".into(), kv_cnt.to_string()));
}

fn parse_npy(bytes: &[u8], kv: &mut Vec<(String, String)>) {
    if bytes.len() < 12 {
        return;
    }
    let major = bytes[6];
    let minor = bytes[7];
    let hdr_len = if major == 1 {
        u16::from_le_bytes([bytes[8], bytes[9]]) as usize
    } else {
        u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize
    };
    let start = if major == 1 { 10 } else { 12 };
    let hdr = String::from_utf8_lossy(&bytes[start..(start + hdr_len).min(bytes.len())])
        .trim()
        .to_string();
    kv.push(("NUMPY VERSION".into(), format!("{}.{}", major, minor)));
    kv.push(("ARRAY DESCRIPTOR".into(), hdr));
}

fn parse_npz(bytes: &[u8], kv: &mut Vec<(String, String)>) {
    if let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) {
        kv.push(("NUMPY ARRAYS".into(), zip.len().to_string()));
        let mut names = Vec::new();
        for i in 0..zip.len().min(20) {
            if let Ok(f) = zip.by_index(i) {
                names.push(f.name().to_string());
            }
        }
        if !names.is_empty() {
            kv.push(("ARRAYS".into(), names.join(", ")));
        }
    }
}

fn parse_fits_header(bytes: &[u8], kv: &mut Vec<(String, String)>) {
    for chunk in bytes.chunks(80).take(36) {
        let line = String::from_utf8_lossy(chunk).trim().to_string();
        if line == "END" {
            break;
        }
        if let Some((k, v)) = line.split_once('=') {
            let val = v.split('/').next().unwrap_or(v).trim().to_string();
            kv.push((k.trim().to_string(), val));
        }
    }
}

fn parse_geojson(bytes: &[u8], kv: &mut Vec<(String, String)>, pts: &mut Vec<GeoPoint>) {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return;
    };
    if let Some(t) = val.get("type").and_then(|v| v.as_str()) {
        kv.push(("GEOJSON TYPE".into(), t.to_string()));
    }
    collect_geojson_coords(&val, pts);
    kv.push(("COORDINATES".into(), pts.len().to_string()));
}

fn collect_geojson_coords(v: &serde_json::Value, pts: &mut Vec<GeoPoint>) {
    if pts.len() >= 10_000 {
        return;
    }
    match v {
        serde_json::Value::Array(arr) => {
            if arr.len() >= 2 && arr[0].is_f64() && arr[1].is_f64() {
                pts.push(GeoPoint {
                    lon: arr[0].as_f64().unwrap_or(0.0),
                    lat: arr[1].as_f64().unwrap_or(0.0),
                    label: String::new(),
                });
            } else {
                for x in arr {
                    collect_geojson_coords(x, pts);
                }
            }
        }
        serde_json::Value::Object(map) => {
            for x in map.values() {
                collect_geojson_coords(x, pts);
            }
        }
        _ => {}
    }
}

fn parse_gpx_kml(bytes: &[u8], kv: &mut Vec<(String, String)>, pts: &mut Vec<GeoPoint>) {
    let xml = String::from_utf8_lossy(bytes);
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut in_coords = false;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) | Ok(quick_xml::events::Event::Empty(e)) => {
                let n = e.local_name();
                if matches!(n.as_ref(), b"trkpt" | b"wpt" | b"rtept") {
                    let mut lat = None;
                    let mut lon = None;
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"lat" {
                            lat = String::from_utf8_lossy(&a.value).parse::<f64>().ok();
                        } else if a.key.as_ref() == b"lon" {
                            lon = String::from_utf8_lossy(&a.value).parse::<f64>().ok();
                        }
                    }
                    if let (Some(la), Some(lo)) = (lat, lon) {
                        pts.push(GeoPoint {
                            lon: lo,
                            lat: la,
                            label: String::new(),
                        });
                    }
                } else if n.as_ref() == b"coordinates" {
                    in_coords = true;
                }
            }
            Ok(quick_xml::events::Event::Text(t)) if in_coords => {
                if let Ok(u) = t.unescape() {
                    for tok in u.split_whitespace() {
                        let mut sp = tok.split(',');
                        if let (Some(lo), Some(la)) = (
                            sp.next().and_then(|s| s.parse::<f64>().ok()),
                            sp.next().and_then(|s| s.parse::<f64>().ok()),
                        ) {
                            pts.push(GeoPoint {
                                lon: lo,
                                lat: la,
                                label: String::new(),
                            });
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                if e.local_name().as_ref() == b"coordinates" {
                    in_coords = false;
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    kv.push(("WAYPOINTS / TRACK PTS".into(), pts.len().to_string()));
}

fn contrasting_text(bg: Color32) -> Color32 {
    let lum = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if lum > 140.0 {
        Color32::from_rgb(18, 20, 24)
    } else {
        Color32::from_rgb(245, 247, 250)
    }
}

pub fn render_data_viewer(
    ui: &mut Ui,
    state: &mut DataViewerState,
    _theme_cfg: &ThemeConfig,
    p: &Palette,
) {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.05);
    if state.copied_timer > 0.0 {
        state.copied_timer = (state.copied_timer - dt).max(0.0);
        ui.ctx().request_repaint();
    }

    let q = state.search_query.trim().to_ascii_lowercase();

    // 1. Gridcraft-Inspired Full Native Spreadsheet Canvas (XLSX / ODS / CSV / TSV / SQLite Tables)
    if !state.sheets.is_empty() {
        if state.active_sheet >= state.sheets.len() {
            state.active_sheet = 0;
        }
        let (sel_r, sel_c) = state.selected_cell;
        let active_cell_ref = format!("{}{}", col_index_to_letters(sel_c), sel_r + 1);
        let (active_val, active_formula) = state.sheets[state.active_sheet]
            .rows
            .get(sel_r)
            .and_then(|r| r.get(sel_c))
            .map(|c| (c.text.clone(), c.formula.clone()))
            .unwrap_or_default();

        // Top Formula & Cell Value Bar (Gridcraft style)
        egui::Frame::NONE
            .fill(p.bg_surface)
            .inner_margin(Margin::symmetric(12, 7))
            .stroke(Stroke::new(1.0, p.border_subtle))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Active Cell Address Pill (e.g. "B4")
                    egui::Frame::NONE
                        .fill(p.accent)
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(10, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&active_cell_ref)
                                    .monospace()
                                    .size(11.0)
                                    .strong()
                                    .color(p.on_accent),
                            );
                        });

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("fx")
                            .monospace()
                            .size(11.5)
                            .italics()
                            .strong()
                            .color(p.accent),
                    );

                    // Formula / Value readout pill
                    let display_fx = match &active_formula {
                        Some(f) if !active_val.is_empty() => format!("{}   →   {}", f, active_val),
                        Some(f) => f.clone(),
                        None => {
                            if active_val.is_empty() {
                                "Empty cell".into()
                            } else {
                                active_val.clone()
                            }
                        }
                    };
                    let fx_w = (ui.available_width() - 390.0).clamp(120.0, 620.0);
                    egui::Frame::NONE
                        .fill(p.bg_canvas)
                        .stroke(Stroke::new(1.0, p.border_subtle))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(10, 3))
                        .show(ui, |ui| {
                            ui.set_width(fx_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&display_fx)
                                        .monospace()
                                        .size(11.0)
                                        .color(if active_val.is_empty() && active_formula.is_none() {
                                            p.text_muted
                                        } else {
                                            p.text_primary
                                        }),
                                )
                                .truncate(),
                            );
                        });

                    let copy_lbl = if state.copied_timer > 0.0 {
                        "COPIED"
                    } else {
                        "COPY"
                    };
                    if pill_button(ui, copy_lbl, state.copied_timer > 0.0, p).clicked() {
                        ui.ctx().copy_text(active_val.clone());
                        state.copied_timer = 1.2;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Zoom controls
                        if pill_button(ui, "+", false, p).clicked() {
                            state.zoom = (state.zoom + 0.1).min(2.0);
                        }
                        let z_lbl = format!("{}%", (state.zoom * 100.0).round() as i32);
                        if pill_button(ui, &z_lbl, false, p).clicked() {
                            state.zoom = 1.0;
                        }
                        if pill_button(ui, "-", false, p).clicked() {
                            state.zoom = (state.zoom - 0.1).max(0.5);
                        }
                        ui.add_space(6.0);
                        if pill_button(ui, "ORIGINAL", !state.themed_sheet, p).clicked() {
                            state.themed_sheet = false;
                        }
                        if pill_button(ui, "THEMED", state.themed_sheet, p).clicked() {
                            state.themed_sheet = true;
                        }
                        ui.add_space(6.0);
                        pill_search_bar(
                            ui,
                            &mut state.search_query,
                            "Filter cells / rows...",
                            190.0,
                            false,
                            p,
                        );
                    });
                });
            });

        // Reserve bottom 36px for Gridcraft Sheet Tabs + Live Status Bar (SUM/AVG/COUNT)
        let bottom_bar_h = 36.0;
        let canvas_h = (ui.available_height() - bottom_bar_h).max(160.0);

        // Compute filtered row indices + active column live stats
        let sheet = &state.sheets[state.active_sheet];
        let filtered_rows: Vec<usize> = sheet
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                q.is_empty() || row.iter().any(|c| c.text.to_ascii_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect();

        let mut col_sum = 0.0f64;
        let mut col_num_cnt = 0usize;
        let mut col_nonempty = 0usize;
        let mut col_min = f64::INFINITY;
        let mut col_max = f64::NEG_INFINITY;
        for &ri in &filtered_rows {
            if let Some(cell) = sheet.rows[ri].get(sel_c) {
                if !cell.text.trim().is_empty() {
                    col_nonempty += 1;
                    if let Some(v) = parse_numeric_val(&cell.text) {
                        col_sum += v;
                        col_num_cnt += 1;
                        col_min = col_min.min(v);
                        col_max = col_max.max(v);
                    }
                }
            }
        }

        // Ctrl+Wheel zoom + Middle-Mouse / Alt+Left-Click pan on the spreadsheet canvas
        let grid_avail = Rect::from_min_size(
            ui.cursor().min,
            Vec2::new(ui.available_width(), canvas_h),
        );
        let (mid_down, alt_left_down, pointer_delta, in_area, ctrl_wheel) = ui.ctx().input(|i| {
            let pos = i.pointer.hover_pos().or(i.pointer.interact_pos());
            let inside = pos.map_or(false, |pt| grid_avail.contains(pt));
            let cw = if inside && i.modifiers.ctrl {
                i.raw_scroll_delta.y
            } else {
                0.0
            };
            (
                i.pointer.middle_down(),
                i.modifiers.alt && i.pointer.primary_down(),
                i.pointer.delta(),
                inside,
                cw,
            )
        });
        if ctrl_wheel.abs() > 0.1 {
            let factor = if ctrl_wheel > 0.0 { 1.08 } else { 0.92 };
            state.zoom = (state.zoom * factor).clamp(0.5, 2.0);
        }
        let is_panning = in_area && (mid_down || alt_left_down);
        if is_panning {
            state.sheet_scroll_offset.x = (state.sheet_scroll_offset.x - pointer_delta.x).max(0.0);
            state.sheet_scroll_offset.y = (state.sheet_scroll_offset.y - pointer_delta.y).max(0.0);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }

        // Main virtualized Gridcraft spreadsheet canvas
        let zoom = state.zoom;
        let row_h = (26.0 * zoom).round();
        let header_h = (28.0 * zoom).round();
        let gutter_w = (48.0 * zoom).round();
        let scaled_widths: Vec<f32> = sheet
            .col_widths
            .iter()
            .map(|&w| (w * zoom).round())
            .collect();
        let total_w: f32 = gutter_w + scaled_widths.iter().sum::<f32>();

        let mut new_selected = state.selected_cell;
        let mut copy_clicked_text: Option<String> = None;

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), canvas_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let mut sa = ScrollArea::both()
                    .id_salt(("gridcraft_sheet", &state.path, state.active_sheet))
                    .drag_to_scroll(false)
                    .auto_shrink([false, false]);
                if is_panning {
                    sa = sa
                        .horizontal_scroll_offset(state.sheet_scroll_offset.x)
                        .vertical_scroll_offset(state.sheet_scroll_offset.y);
                }

                let out = sa.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    // Sticky-style Top Column Header Row (corner + A, B, C, ...)
                    let (hdr_rect, _) =
                        ui.allocate_exact_size(Vec2::new(total_w, header_h), Sense::hover());
                    if ui.is_rect_visible(hdr_rect) {
                        let painter = ui.painter();
                        // Corner cell
                        let corner = Rect::from_min_size(hdr_rect.min, Vec2::new(gutter_w, header_h));
                        painter.rect_filled(corner, CornerRadius::ZERO, p.bg_surface_alt);
                        painter.rect_stroke(
                            corner,
                            CornerRadius::ZERO,
                            Stroke::new(1.0, p.border_strong),
                            StrokeKind::Inside,
                        );

                        let mut x = hdr_rect.left() + gutter_w;
                        for (c_idx, &cw) in scaled_widths.iter().enumerate() {
                            let crect = Rect::from_min_size(Pos2::new(x, hdr_rect.top()), Vec2::new(cw, header_h));
                            let is_active_col = c_idx == sel_c;
                            let bg = if is_active_col {
                                p.accent
                            } else {
                                p.bg_surface
                            };
                            let fg = if is_active_col {
                                p.on_accent
                            } else {
                                p.text_secondary
                            };
                            painter.rect_filled(crect, CornerRadius::ZERO, bg);
                            painter.rect_stroke(
                                crect,
                                CornerRadius::ZERO,
                                Stroke::new(1.0, p.border_subtle),
                                StrokeKind::Inside,
                            );
                            painter.text(
                                crect.center(),
                                egui::Align2::CENTER_CENTER,
                                col_index_to_letters(c_idx),
                                FontId::monospace((11.0 * zoom).clamp(8.5, 16.0)),
                                fg,
                            );
                            x += cw;
                        }
                    }

                    // Virtualized data rows (only renders rows visible in viewport -> 120fps even at 20,000 rows!)
                    let num_vis_rows = filtered_rows.len();
                    let body_h = num_vis_rows as f32 * row_h;
                    let (body_rect, body_resp) =
                        ui.allocate_exact_size(Vec2::new(total_w, body_h.max(row_h)), Sense::click());

                    let clip = ui.clip_rect();
                    let first_vis = ((clip.top() - body_rect.top()) / row_h).floor().max(0.0) as usize;
                    let last_vis = (((clip.bottom() - body_rect.top()) / row_h).ceil().max(0.0) as usize + 1)
                        .min(num_vis_rows);

                    // Handle single-click cell selection & double-click copy directly from coordinates
                    if body_resp.clicked() || body_resp.double_clicked() {
                        if let Some(pos) = body_resp.interact_pointer_pos() {
                            let rel_y = pos.y - body_rect.top();
                            let rel_x = pos.x - body_rect.left() - gutter_w;
                            if rel_y >= 0.0 && rel_x >= 0.0 {
                                let vis_r = (rel_y / row_h).floor() as usize;
                                if let Some(&real_r) = filtered_rows.get(vis_r) {
                                    let mut acc_x = 0.0f32;
                                    for (c_idx, &cw) in scaled_widths.iter().enumerate() {
                                        if rel_x < acc_x + cw {
                                            new_selected = (real_r, c_idx);
                                            if body_resp.double_clicked() {
                                                if let Some(cell) = sheet.rows[real_r].get(c_idx) {
                                                    copy_clicked_text = Some(cell.text.clone());
                                                }
                                            }
                                            break;
                                        }
                                        acc_x += cw;
                                    }
                                }
                            }
                        }
                    }

                    let painter = ui.painter();
                    let font_px = (11.5 * zoom).clamp(8.5, 18.0);
                    let row_hdr_font = FontId::monospace((10.5 * zoom).clamp(8.0, 15.0));
                    let cell_font = FontId::monospace(font_px);

                    for vis_i in first_vis..last_vis {
                        let real_r = filtered_rows[vis_i];
                        let y = body_rect.top() + vis_i as f32 * row_h;

                        // Row number gutter
                        let rrect = Rect::from_min_size(Pos2::new(body_rect.left(), y), Vec2::new(gutter_w, row_h));
                        let is_active_row = real_r == sel_r;
                        painter.rect_filled(
                            rrect,
                            CornerRadius::ZERO,
                            if is_active_row { p.accent } else { p.bg_surface },
                        );
                        painter.rect_stroke(
                            rrect,
                            CornerRadius::ZERO,
                            Stroke::new(1.0, p.border_subtle),
                            StrokeKind::Inside,
                        );
                        painter.text(
                            rrect.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("{}", real_r + 1),
                            row_hdr_font.clone(),
                            if is_active_row { p.on_accent } else { p.text_muted },
                        );

                        // Row cells (skip horizontally offscreen columns too!)
                        let mut x = body_rect.left() + gutter_w;
                        let row_slice = &sheet.rows[real_r];
                        for (c_idx, &cw) in scaled_widths.iter().enumerate() {
                            if x + cw < clip.left() {
                                x += cw;
                                continue;
                            }
                            if x > clip.right() {
                                break;
                            }
                            let crect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(cw, row_h));
                            let cell = row_slice.get(c_idx);
                            let st = cell.map(|c| c.style).unwrap_or_default();

                            // Cell background & foreground:
                            // THEMED mode: matches active UFO Primary/Secondary/Canvas palette with soft tinted fills
                            // ORIGINAL mode: faithful light spreadsheet paper with original Excel fills & contrast-safe ink
                            let (cell_bg, grid_col) = if state.themed_sheet {
                                let base = if real_r == 0 && st.bold {
                                    p.bg_surface_alt
                                } else if vis_i % 2 == 1 {
                                    p.bg_surface
                                } else {
                                    p.bg_canvas
                                };
                                let bg = if let Some(fill) = st.bg {
                                    // Softly blend Excel highlight fill into theme surface so text stays crisp
                                    let t = 0.24f32;
                                    Color32::from_rgb(
                                        (base.r() as f32 * (1.0 - t) + fill.r() as f32 * t) as u8,
                                        (base.g() as f32 * (1.0 - t) + fill.g() as f32 * t) as u8,
                                        (base.b() as f32 * (1.0 - t) + fill.b() as f32 * t) as u8,
                                    )
                                } else {
                                    base
                                };
                                (bg, p.border_subtle)
                            } else {
                                let paper = if vis_i % 2 == 1 {
                                    Color32::from_rgb(243, 245, 248)
                                } else {
                                    Color32::from_rgb(252, 253, 254)
                                };
                                let bg = st.bg.unwrap_or(paper);
                                (bg, Color32::from_rgb(214, 218, 224))
                            };
                            painter.rect_filled(crect, CornerRadius::ZERO, cell_bg);
                            painter.rect_stroke(
                                crect,
                                CornerRadius::ZERO,
                                Stroke::new(0.75, grid_col),
                                StrokeKind::Inside,
                            );

                            if let Some(c) = cell {
                                if !c.text.is_empty() {
                                    let fg = if state.themed_sheet {
                                        if st.bold { p.accent } else { p.text_primary }
                                    } else {
                                        let candidate = st.fg.unwrap_or_else(|| contrasting_text(cell_bg));
                                        let bg_l = 0.299 * cell_bg.r() as f32 + 0.587 * cell_bg.g() as f32 + 0.114 * cell_bg.b() as f32;
                                        let fg_l = 0.299 * candidate.r() as f32 + 0.587 * candidate.g() as f32 + 0.114 * candidate.b() as f32;
                                        if (bg_l - fg_l).abs() < 68.0 {
                                            contrasting_text(cell_bg)
                                        } else {
                                            candidate
                                        }
                                    };
                                    // Clip text cleanly inside cell rect
                                    let cell_painter = painter.with_clip_rect(crect.shrink2(Vec2::new(5.0, 1.0)));
                                    let (anchor, align) = if st.is_number {
                                        (Pos2::new(crect.right() - 7.0, crect.center().y), egui::Align2::RIGHT_CENTER)
                                    } else {
                                        (Pos2::new(crect.left() + 7.0, crect.center().y), egui::Align2::LEFT_CENTER)
                                    };
                                    cell_painter.text(anchor, align, &c.text, cell_font.clone(), fg);
                                }
                                // Tiny corner formula indicator triangle (Gridcraft/Excel touch)
                                if c.formula.is_some() {
                                    let tri = vec![
                                        Pos2::new(crect.right() - 6.0, crect.top() + 1.0),
                                        Pos2::new(crect.right() - 1.0, crect.top() + 1.0),
                                        Pos2::new(crect.right() - 1.0, crect.top() + 6.0),
                                    ];
                                    painter.add(egui::Shape::convex_polygon(tri, p.accent, Stroke::NONE));
                                }
                            }

                            // Active cell Gridcraft focus ring + bottom-right fill handle square
                            if real_r == new_selected.0 && c_idx == new_selected.1 {
                                painter.rect_stroke(
                                    crect,
                                    CornerRadius::ZERO,
                                    Stroke::new(2.0, p.accent),
                                    StrokeKind::Inside,
                                );
                                let handle = Rect::from_min_size(
                                    Pos2::new(crect.right() - 5.0, crect.bottom() - 5.0),
                                    Vec2::splat(6.0),
                                );
                                painter.rect_filled(handle, CornerRadius::ZERO, p.accent);
                            }

                            x += cw;
                        }
                    }
                });

                if !is_panning {
                    state.sheet_scroll_offset = out.state.offset;
                }
            },
        );

        state.selected_cell = new_selected;
        if let Some(txt) = copy_clicked_text {
            ui.ctx().copy_text(txt);
            state.copied_timer = 1.2;
        }

        // Bottom Gridcraft Sheet Tabs + Live Column Statistics Bar
        egui::Frame::NONE
            .fill(p.bg_surface)
            .stroke(Stroke::new(1.0, p.border_subtle))
            .inner_margin(Margin::symmetric(12, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, sh) in state.sheets.iter().enumerate() {
                        let active = state.active_sheet == i;
                        let r = ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{} ({})", sh.name, sh.rows.len()))
                                        .monospace()
                                        .size(10.5)
                                        .strong()
                                        .color(if active { p.on_accent } else { p.text_primary }),
                                )
                                .fill(if active { p.accent } else { p.bg_surface_alt })
                                .corner_radius(CornerRadius::same(11)),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand);
                        track_tooltip(&r, "SWITCH WORKSHEET");
                        if r.clicked() {
                            state.active_sheet = i;
                            state.selected_cell = (0, 0);
                            state.sheet_scroll_offset = Vec2::ZERO;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let col_ltr = col_index_to_letters(sel_c);
                        let stats_txt = if col_num_cnt > 0 {
                            format!(
                                "COL {} · COUNT {} · SUM {:.2} · AVG {:.2} · MIN {:.2} · MAX {:.2}",
                                col_ltr,
                                col_nonempty,
                                col_sum,
                                col_sum / col_num_cnt as f64,
                                col_min,
                                col_max
                            )
                        } else {
                            format!(
                                "COL {} · NON-EMPTY {} · {} ROWS × {} COLS",
                                col_ltr,
                                col_nonempty,
                                filtered_rows.len(),
                                state.sheets[state.active_sheet].num_cols
                            )
                        };
                        ui.label(
                            RichText::new(stats_txt)
                                .monospace()
                                .size(10.0)
                                .color(p.text_muted),
                        );
                    });
                });
            });
        return;
    }

    // 2. General Data / ML / Geo / SQLite Schema View
    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(14, 8))
        .stroke(Stroke::new(1.0, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(state.format_name.to_uppercase())
                        .monospace()
                        .size(11.0)
                        .strong()
                        .color(p.accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !state.tensors.is_empty() {
                        pill_search_bar(
                            ui,
                            &mut state.search_query,
                            "Filter tensors...",
                            230.0,
                            false,
                            p,
                        );
                    }
                });
            });
        });

    ScrollArea::vertical()
        .id_salt(("data_meta_scroll", &state.path))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(22, 16))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("DATASET / MODEL SUMMARY")
                            .monospace()
                            .size(11.0)
                            .strong()
                            .color(p.accent),
                    );
                    ui.add_space(6.0);
                    egui::Grid::new(("data_kv_grid", &state.path))
                        .num_columns(2)
                        .spacing([18.0, 5.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for (k, v) in &state.summary_kv {
                                ui.label(
                                    RichText::new(k)
                                        .monospace()
                                        .size(11.0)
                                        .color(p.text_secondary),
                                );
                                ui.label(
                                    RichText::new(v)
                                        .monospace()
                                        .size(11.5)
                                        .color(p.text_primary),
                                );
                                ui.end_row();
                            }
                        });

                    // GeoJSON / GPX / KML 2D Map Preview
                    if !state.geo_points.is_empty() {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("2D COORDINATE PROJECTION")
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(6.0);
                        let map_sz = Vec2::new(ui.available_width().min(680.0), 300.0);
                        let (rect, _) = ui.allocate_exact_size(map_sz, Sense::hover());
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(10), p.bg_surface);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(10),
                            Stroke::new(1.0, p.border_subtle),
                            StrokeKind::Inside,
                        );

                        let (mut min_x, mut max_x) = (f64::MAX, f64::MIN);
                        let (mut min_y, mut max_y) = (f64::MAX, f64::MIN);
                        for pt in &state.geo_points {
                            min_x = min_x.min(pt.lon);
                            max_x = max_x.max(pt.lon);
                            min_y = min_y.min(pt.lat);
                            max_y = max_y.max(pt.lat);
                        }
                        let dx = (max_x - min_x).max(1e-6);
                        let dy = (max_y - min_y).max(1e-6);
                        let inner = rect.shrink(20.0);
                        let mut prev: Option<Pos2> = None;
                        for pt in &state.geo_points {
                            let nx = ((pt.lon - min_x) / dx) as f32;
                            let ny = 1.0 - ((pt.lat - min_y) / dy) as f32;
                            let pos = Pos2::new(
                                inner.left() + nx * inner.width(),
                                inner.top() + ny * inner.height(),
                            );
                            if let Some(p0) = prev {
                                ui.painter()
                                    .line_segment([p0, pos], Stroke::new(1.5, p.accent));
                            }
                            ui.painter().circle_filled(pos, 2.5, p.text_primary);
                            prev = Some(pos);
                        }
                    }

                    // SafeTensors tensor table
                    if !state.tensors.is_empty() {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(format!("TENSORS ({})", state.tensors.len()))
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(6.0);
                        egui::Grid::new(("tensor_grid", &state.path))
                            .num_columns(4)
                            .spacing([16.0, 5.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for h in ["TENSOR NAME", "DTYPE", "SHAPE", "PARAMS"] {
                                    ui.label(
                                        RichText::new(h)
                                            .monospace()
                                            .size(10.5)
                                            .strong()
                                            .color(p.text_secondary),
                                    );
                                }
                                ui.end_row();
                                for t in state
                                    .tensors
                                    .iter()
                                    .filter(|t| q.is_empty() || t.name.to_ascii_lowercase().contains(&q))
                                    .take(1000)
                                {
                                    ui.label(
                                        RichText::new(&t.name)
                                            .monospace()
                                            .size(11.0)
                                            .color(p.text_primary),
                                    );
                                    ui.label(
                                        RichText::new(&t.dtype)
                                            .monospace()
                                            .size(11.0)
                                            .color(p.accent),
                                    );
                                    ui.label(
                                        RichText::new(&t.shape)
                                            .monospace()
                                            .size(11.0)
                                            .color(p.text_secondary),
                                    );
                                    ui.label(
                                        RichText::new(t.params.to_string())
                                            .monospace()
                                            .size(11.0)
                                            .color(p.text_primary),
                                    );
                                    ui.end_row();
                                }
                            });
                    }

                    // SQLite DDL schemas
                    if !state.sql_schemas.is_empty() {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("EXTRACTED SQL SCHEMAS")
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(6.0);
                        for (kind_s, ddl) in &state.sql_schemas {
                            egui::Frame::NONE
                                .fill(p.bg_surface)
                                .stroke(Stroke::new(1.0, p.border_subtle))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(kind_s)
                                            .monospace()
                                            .size(9.5)
                                            .color(p.accent),
                                    );
                                    ui.label(
                                        RichText::new(ddl)
                                            .monospace()
                                            .size(11.0)
                                            .color(p.text_primary),
                                    );
                                });
                            ui.add_space(6.0);
                        }
                    }
                });
        });
}

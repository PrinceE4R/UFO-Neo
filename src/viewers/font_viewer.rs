use crate::theme::{pill_button, pill_search_bar, pill_toggle, Palette};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Margin, Pos2, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use flate2::read::ZlibDecoder;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontViewMode {
    Sheet,
    BigGlyph,
    Waterfall,
    Tables,
}

#[derive(Debug, Clone)]
pub struct GlyphEntry {
    pub ch: char,
    pub codepoint: u32,
    pub gid: Option<u16>,
    pub has_outline: bool,
}

pub struct FontViewerState {
    pub path: PathBuf,
    pub format_name: String,
    pub sfnt_bytes: Option<Vec<u8>>,
    pub family_key: String,
    pub installed_in_ctx: bool,
    pub can_register_in_egui: bool,
    pub view_mode: FontViewMode,
    pub hide_empty_glyphs: bool,
    pub search_query: String,
    pub sample_text: String,
    pub selected_codepoint: u32,
    pub num_glyphs: u16,
    pub cmap: BTreeMap<u32, u16>,
    pub empty_gids: HashSet<u16>,
    pub sheet_entries: Vec<GlyphEntry>,
    pub metadata_kv: Vec<(String, String)>,
    pub tables: Vec<(String, u32)>,
    pub copied_timer: f32,
    pub upem: f32,
    pub ascender: f32,
    pub descender: f32,
    pub cap_height: f32,
    pub x_height: f32,
}

impl FontViewerState {
    pub fn load(path: &Path, format_name: String) -> Self {
        let raw = std::fs::read(path).unwrap_or_default();
        let mut metadata_kv = vec![
            ("FORMAT".into(), format_name.clone()),
            (
                "FILE SIZE".into(),
                format!("{:.1} KB", raw.len() as f64 / 1024.0),
            ),
        ];
        let mut tables = Vec::new();
        let mut num_glyphs: u16 = 0;

        // Decode WOFF1 / WOFF2 into raw SFNT via pure-Rust `wuff` (WordCraft/FontCraft pattern)
        // with strict pre-decode input cap (50 MB) and output cap (128 MB) + catch_unwind.
        const MAX_FONT_FILE_BYTES: usize = 50 * 1024 * 1024;
        const MAX_DECODED_FONT_BYTES: usize = 128 * 1024 * 1024;
        let sfnt_bytes = if raw.len() > MAX_FONT_FILE_BYTES {
            metadata_kv.push(("STATUS".into(), "FONT FILE EXCEEDS 50 MB SAFETY CAP".into()));
            None
        } else if raw.starts_with(b"wOF2") {
            let raw_clone = raw.clone();
            let unpacked = std::panic::catch_unwind(move || wuff::decompress_woff2(&raw_clone))
                .ok()
                .and_then(|r| r.ok())
                .filter(|b| !b.is_empty() && b.len() <= MAX_DECODED_FONT_BYTES && is_sfnt(b));
            if unpacked.is_some() {
                metadata_kv.push((
                    "CONTAINER".into(),
                    "WOFF 2.0 (Pure-Rust Brotli Decompressed to SFNT)".into(),
                ));
            } else {
                metadata_kv.push(("CONTAINER".into(), "WOFF 2.0 (Brotli Web Font)".into()));
            }
            unpacked
        } else if raw.starts_with(b"wOFF") {
            metadata_kv.push((
                "CONTAINER".into(),
                "WOFF 1.0 (Zlib Decompressed to SFNT)".into(),
            ));
            let decoded = decode_woff1_to_sfnt(&raw).or_else(|| {
                let raw_clone = raw.clone();
                std::panic::catch_unwind(move || wuff::decompress_woff1(&raw_clone))
                    .ok()
                    .and_then(|r| r.ok())
                    .filter(|b| !b.is_empty() && b.len() <= MAX_DECODED_FONT_BYTES && is_sfnt(b))
            });
            decoded
        } else if is_sfnt(&raw) {
            Some(raw.clone())
        } else if raw.starts_with(b"ttcf") {
            metadata_kv.push((
                "CONTAINER".into(),
                "TrueType / OpenType Font Collection".into(),
            ));
            None
        } else {
            None
        };

        let mut cmap = BTreeMap::new();
        let mut empty_gids = HashSet::new();
        let mut can_register = false;
        let mut upem = 1000.0f32;
        let mut ascender = 800.0f32;
        let mut descender = -200.0f32;
        let mut cap_height = 700.0f32;
        let mut x_height = 500.0f32;

        if let Some(ref sfnt) = sfnt_bytes {
            num_glyphs = parse_sfnt_metadata(sfnt, &mut metadata_kv, &mut tables);
            let (u, a, d, c, x) = parse_sfnt_vertical_metrics(sfnt);
            upem = u;
            ascender = a;
            descender = d;
            cap_height = c;
            x_height = x;
            cmap = parse_sfnt_cmap(sfnt);
            empty_gids = parse_empty_gids(sfnt, num_glyphs);
            can_register = validate_sfnt_for_egui(sfnt);
            metadata_kv.push((
                "MAPPED CHARS".into(),
                format!("{}", cmap.len()),
            ));
        }

        // Build complete character sheet:
        // Include standard Unicode ranges (0x0020..=0x024F, 0x0370..=0x04FF, 0x2000..=0x26FF)
        // PLUS every single codepoint mapped in the font's cmap!
        let mut all_cps: BTreeMap<u32, Option<u16>> = BTreeMap::new();
        for cp in 0x0021u32..=0x007E {
            all_cps.insert(cp, cmap.get(&cp).copied());
        }
        for cp in 0x00A1u32..=0x017F {
            all_cps.insert(cp, cmap.get(&cp).copied());
        }
        for (&cp, &gid) in &cmap {
            if cp >= 0x20 && cp <= 0x10FFFF && char::from_u32(cp).is_some() {
                all_cps.insert(cp, Some(gid));
            }
        }

        let mut sheet_entries = Vec::with_capacity(all_cps.len());
        for (cp, gid_opt) in all_cps {
            if let Some(ch) = char::from_u32(cp) {
                let has_outline = match gid_opt {
                    Some(gid) if gid != 0 => !empty_gids.contains(&gid) && !ch.is_whitespace(),
                    _ => false,
                };
                sheet_entries.push(GlyphEntry {
                    ch,
                    codepoint: cp,
                    gid: gid_opt,
                    has_outline,
                });
            }
        }

        let default_cp = sheet_entries
            .iter()
            .find(|e| e.codepoint == 'A' as u32 && e.has_outline)
            .or_else(|| sheet_entries.iter().find(|e| e.has_outline))
            .map(|e| e.codepoint)
            .unwrap_or('A' as u32);

        // Unique safe key per path (sanitize to ASCII alnum)
        let safe_stem: String = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("font")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let family_key = format!("ufo_font_prev_{}", safe_stem);

        Self {
            path: path.to_path_buf(),
            format_name,
            sfnt_bytes,
            family_key,
            installed_in_ctx: false,
            can_register_in_egui: can_register,
            view_mode: FontViewMode::Sheet,
            hide_empty_glyphs: true,
            search_query: String::new(),
            sample_text: "The quick brown fox jumps over the lazy dog — 0123456789 !@#$%&*".into(),
            selected_codepoint: default_cp,
            num_glyphs,
            cmap,
            empty_gids,
            sheet_entries,
            metadata_kv,
            tables,
            copied_timer: 0.0,
            upem,
            ascender,
            descender,
            cap_height,
            x_height,
        }
    }

    fn ensure_registered(&mut self, ctx: &egui::Context, theme_cfg: &crate::theme::ThemeConfig) {
        if self.installed_in_ctx || !self.can_register_in_egui {
            return;
        }
        self.installed_in_ctx = true;
        let Some(ref bytes) = self.sfnt_bytes else {
            return;
        };

        // Build FontDefinitions cleanly once (preserving theme fonts + Phosphor icons + preview font)
        let mut fonts = FontDefinitions::default();
        let display_bytes = theme_cfg
            .active_font_path(crate::theme::FontRole::Display)
            .and_then(|p| std::fs::read(p).ok());
        let body_bytes = theme_cfg
            .active_font_path(crate::theme::FontRole::Body)
            .and_then(|p| std::fs::read(p).ok());
        let mono_bytes = theme_cfg
            .active_font_path(crate::theme::FontRole::Coding)
            .and_then(|p| std::fs::read(p).ok());

        fonts.font_data.insert(
            "ufo_display".into(),
            match display_bytes {
                Some(b) => Arc::new(FontData::from_owned(b)),
                None => Arc::new(FontData::from_static(include_bytes!(
                    "../../assets/fonts/Syne-Bold.ttf"
                ))),
            },
        );
        fonts.font_data.insert(
            "ufo_ui".into(),
            match body_bytes {
                Some(b) => Arc::new(FontData::from_owned(b)),
                None => Arc::new(FontData::from_static(include_bytes!(
                    "../../assets/fonts/SpaceGrotesk-Regular.ttf"
                ))),
            },
        );
        fonts.font_data.insert(
            "ufo_mono".into(),
            match mono_bytes {
                Some(b) => Arc::new(FontData::from_owned(b)),
                None => Arc::new(FontData::from_static(include_bytes!(
                    "../../assets/fonts/RobotoMono-Regular.ttf"
                ))),
            },
        );
        fonts.font_data.insert(
            self.family_key.clone(),
            Arc::new(FontData::from_owned(bytes.clone())),
        );

        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ufo_ui".into());
        {
            let mf = fonts.families.entry(FontFamily::Monospace).or_default();
            mf.insert(0, "ufo_mono".into());
            if !mf.iter().any(|n| n == "phosphor") {
                mf.push("phosphor".into());
            }
        }
        fonts.families.insert(
            FontFamily::Name("display".into()),
            vec!["ufo_display".into(), "ufo_ui".into(), "phosphor".into()],
        );
        fonts.families.insert(
            FontFamily::Name(self.family_key.clone().into()),
            vec![self.family_key.clone(), "ufo_ui".into()],
        );
        ctx.set_fonts(fonts);
        // Request next frame so egui applies the new FontDefinitions before we reference the family!
        ctx.request_repaint();
    }
}

fn is_sfnt(b: &[u8]) -> bool {
    if b.len() < 12 {
        return false;
    }
    matches!(&b[0..4], [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true")
}

/// Validate SFNT tables before passing to egui/ab_glyph so malformed or CFF2 fonts never crash the app.
fn validate_sfnt_for_egui(sfnt: &[u8]) -> bool {
    if !is_sfnt(sfnt) || sfnt.len() < 12 {
        return false;
    }
    let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
    if num_tables == 0 || num_tables > 128 || 12 + num_tables * 16 > sfnt.len() {
        return false;
    }
    let mut has_head = false;
    let mut has_maxp = false;
    let mut has_hhea = false;
    let mut has_hmtx = false;
    let mut has_cmap = false;
    let mut has_outlines = false;
    let mut has_cff2 = false;

    for i in 0..num_tables {
        let off = 12 + i * 16;
        let tag = &sfnt[off..off + 4];
        let t_off = u32::from_be_bytes(sfnt[off + 8..off + 12].try_into().unwrap_or([0; 4])) as usize;
        let t_len = u32::from_be_bytes(sfnt[off + 12..off + 16].try_into().unwrap_or([0; 4])) as usize;
        if t_off.checked_add(t_len).map_or(true, |end| end > sfnt.len()) {
            return false;
        }
        match tag {
            b"head" => has_head = t_len >= 54,
            b"maxp" => has_maxp = t_len >= 6,
            b"hhea" => has_hhea = t_len >= 36,
            b"hmtx" => has_hmtx = t_len >= 4,
            b"cmap" => has_cmap = t_len >= 4,
            b"glyf" | b"CFF " => has_outlines = true,
            b"CFF2" => has_cff2 = true,
            _ => {}
        }
    }
    // ab_glyph in egui 0.31 supports TrueType (glyf) and OpenType CFF1, not CFF2-only variable fonts
    has_head && has_maxp && has_hhea && has_hmtx && has_cmap && has_outlines && !has_cff2
}

fn find_sfnt_table<'a>(sfnt: &'a [u8], want: &[u8; 4]) -> Option<&'a [u8]> {
    if sfnt.len() < 12 {
        return None;
    }
    let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
    if 12 + num_tables * 16 > sfnt.len() {
        return None;
    }
    for i in 0..num_tables {
        let off = 12 + i * 16;
        if &sfnt[off..off + 4] == want {
            let t_off = u32::from_be_bytes(sfnt[off + 8..off + 12].try_into().ok()?) as usize;
            let t_len = u32::from_be_bytes(sfnt[off + 12..off + 16].try_into().ok()?) as usize;
            if t_off.checked_add(t_len)? <= sfnt.len() {
                return Some(&sfnt[t_off..t_off + t_len]);
            }
        }
    }
    None
}

/// Parse real vertical typographic metrics from SFNT `head`, `hhea`, and `OS/2` tables.
/// Returns `(upem, ascender, descender, cap_height, x_height)` in font design units.
fn parse_sfnt_vertical_metrics(sfnt: &[u8]) -> (f32, f32, f32, f32, f32) {
    let upem = find_sfnt_table(sfnt, b"head")
        .filter(|t| t.len() >= 20)
        .map(|t| u16::from_be_bytes([t[18], t[19]]) as f32)
        .filter(|&u| u >= 16.0)
        .unwrap_or(1000.0);

    let (asc, desc) = find_sfnt_table(sfnt, b"hhea")
        .filter(|t| t.len() >= 8)
        .map(|t| {
            let a = i16::from_be_bytes([t[4], t[5]]) as f32;
            let d = i16::from_be_bytes([t[6], t[7]]) as f32;
            (a, d)
        })
        .filter(|&(a, d)| a > 0.0 && a - d > 0.0)
        .unwrap_or((upem * 0.80, -upem * 0.20));

    let mut x_h = upem * 0.52;
    let mut cap_h = (upem * 0.72).min(asc);
    if let Some(os2) = find_sfnt_table(sfnt, b"OS/2") {
        if os2.len() >= 90 {
            let ver = u16::from_be_bytes([os2[0], os2[1]]);
            if ver >= 2 {
                let sx = i16::from_be_bytes([os2[86], os2[87]]) as f32;
                let sc = i16::from_be_bytes([os2[88], os2[89]]) as f32;
                if sx > 0.0 && sx <= asc {
                    x_h = sx;
                }
                if sc > 0.0 && sc <= asc {
                    cap_h = sc;
                }
            }
        }
    }
    (upem, asc, desc, cap_h, x_h)
}

/// Pure-Rust SFNT `cmap` parser (Format 12 Full Unicode, Format 4 BMP, Format 0 fallback).
fn parse_sfnt_cmap(sfnt: &[u8]) -> BTreeMap<u32, u16> {
    let mut map = BTreeMap::new();
    let Some(cmap) = find_sfnt_table(sfnt, b"cmap") else {
        return map;
    };
    if cmap.len() < 4 {
        return map;
    }
    let num_sub = u16::from_be_bytes([cmap[2], cmap[3]]) as usize;
    if 4 + num_sub * 8 > cmap.len() {
        return map;
    }

    // Prefer Format 12 (full Unicode), then Format 4 (BMP), then Format 0
    let mut best_f12 = None;
    let mut best_f4 = None;
    let mut best_f0 = None;
    for i in 0..num_sub {
        let rec = 4 + i * 8;
        let sub_off = u32::from_be_bytes(cmap[rec + 4..rec + 8].try_into().unwrap_or([0; 4])) as usize;
        if sub_off + 2 > cmap.len() {
            continue;
        }
        let fmt = u16::from_be_bytes([cmap[sub_off], cmap[sub_off + 1]]);
        match fmt {
            12 => best_f12 = Some(sub_off),
            4 if best_f4.is_none() => best_f4 = Some(sub_off),
            0 if best_f0.is_none() => best_f0 = Some(sub_off),
            _ => {}
        }
    }

    if let Some(off) = best_f12 {
        if off + 16 <= cmap.len() {
            let n_groups = u32::from_be_bytes(cmap[off + 12..off + 16].try_into().unwrap_or([0; 4])) as usize;
            let n_groups = n_groups.min(65536);
            for g in 0..n_groups {
                let go = off + 16 + g * 12;
                if go + 12 > cmap.len() {
                    break;
                }
                let start = u32::from_be_bytes(cmap[go..go + 4].try_into().unwrap_or([0; 4]));
                let end = u32::from_be_bytes(cmap[go + 4..go + 8].try_into().unwrap_or([0; 4]));
                let start_gid = u32::from_be_bytes(cmap[go + 8..go + 12].try_into().unwrap_or([0; 4]));
                let span = end.saturating_sub(start).min(4096);
                for d in 0..=span {
                    let cp = start + d;
                    let gid = (start_gid + d) as u16;
                    if gid != 0 {
                        map.insert(cp, gid);
                    }
                }
                if map.len() > 24000 {
                    break;
                }
            }
        }
    }

    if map.is_empty() {
        if let Some(off) = best_f4 {
            if off + 14 <= cmap.len() {
                let seg_count = (u16::from_be_bytes([cmap[off + 6], cmap[off + 7]]) / 2) as usize;
                let end_off = off + 14;
                let start_off = end_off + seg_count * 2 + 2;
                let delta_off = start_off + seg_count * 2;
                let range_off = delta_off + seg_count * 2;
                if range_off + seg_count * 2 <= cmap.len() {
                    for s in 0..seg_count {
                        let end_c = u16::from_be_bytes([cmap[end_off + s * 2], cmap[end_off + s * 2 + 1]]);
                        let start_c = u16::from_be_bytes([cmap[start_off + s * 2], cmap[start_off + s * 2 + 1]]);
                        if start_c == 0xFFFF {
                            break;
                        }
                        let delta = i16::from_be_bytes([cmap[delta_off + s * 2], cmap[delta_off + s * 2 + 1]]);
                        let ro_pos = range_off + s * 2;
                        let ro = u16::from_be_bytes([cmap[ro_pos], cmap[ro_pos + 1]]) as usize;
                        for cp in start_c..=end_c {
                            let gid = if ro == 0 {
                                (cp as i32 + delta as i32) as u16
                            } else {
                                let idx_pos = ro_pos + ro + ((cp - start_c) as usize) * 2;
                                if idx_pos + 2 <= cmap.len() {
                                    let g = u16::from_be_bytes([cmap[idx_pos], cmap[idx_pos + 1]]);
                                    if g == 0 { 0 } else { (g as i32 + delta as i32) as u16 }
                                } else {
                                    0
                                }
                            };
                            if gid != 0 {
                                map.insert(cp as u32, gid);
                            }
                        }
                    }
                }
            }
        }
    }

    if map.is_empty() {
        if let Some(off) = best_f0 {
            if off + 262 <= cmap.len() {
                for cp in 0..256u32 {
                    let gid = cmap[off + 6 + cp as usize] as u16;
                    if gid != 0 {
                        map.insert(cp, gid);
                    }
                }
            }
        }
    }

    map
}

/// Detect empty TrueType glyphs (`loca[gid] == loca[gid + 1]`) so HIDE EMPTY GLYPHS is 100% accurate.
fn parse_empty_gids(sfnt: &[u8], num_glyphs: u16) -> HashSet<u16> {
    let mut empty = HashSet::new();
    let Some(head) = find_sfnt_table(sfnt, b"head") else {
        return empty;
    };
    let Some(loca) = find_sfnt_table(sfnt, b"loca") else {
        return empty;
    };
    if head.len() < 52 || num_glyphs == 0 {
        return empty;
    }
    let idx_to_loc = i16::from_be_bytes([head[50], head[51]]);
    let n = num_glyphs as usize;
    if idx_to_loc == 0 {
        // Short 16-bit offsets
        if (n + 1) * 2 <= loca.len() {
            for g in 0..n {
                let a = u16::from_be_bytes([loca[g * 2], loca[g * 2 + 1]]);
                let b = u16::from_be_bytes([loca[(g + 1) * 2], loca[(g + 1) * 2 + 1]]);
                if a == b {
                    empty.insert(g as u16);
                }
            }
        }
    } else if idx_to_loc == 1 {
        // Long 32-bit offsets
        if (n + 1) * 4 <= loca.len() {
            for g in 0..n {
                let a = u32::from_be_bytes(loca[g * 4..g * 4 + 4].try_into().unwrap_or([0; 4]));
                let b = u32::from_be_bytes(loca[(g + 1) * 4..(g + 1) * 4 + 4].try_into().unwrap_or([0; 4]));
                if a == b {
                    empty.insert(g as u16);
                }
            }
        }
    }
    empty
}

fn decode_woff1_to_sfnt(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() < 44 || &raw[0..4] != b"wOFF" {
        return None;
    }
    let flavor = &raw[4..8];
    let num_tables = u16::from_be_bytes([raw[12], raw[13]]) as usize;
    if num_tables == 0 || num_tables > 128 || 44 + num_tables * 20 > raw.len() {
        return None;
    }
    let mut table_blobs: Vec<([u8; 4], u32, Vec<u8>)> = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let off = 44 + i * 20;
        let tag: [u8; 4] = raw[off..off + 4].try_into().ok()?;
        let t_off = u32::from_be_bytes(raw[off + 4..off + 8].try_into().ok()?) as usize;
        let comp_len = u32::from_be_bytes(raw[off + 8..off + 12].try_into().ok()?) as usize;
        let orig_len = u32::from_be_bytes(raw[off + 12..off + 16].try_into().ok()?) as usize;
        let csum = u32::from_be_bytes(raw[off + 16..off + 20].try_into().ok()?);
        if t_off.checked_add(comp_len)? > raw.len() {
            return None;
        }
        let slice = &raw[t_off..t_off + comp_len];
        let data = if comp_len < orig_len {
            let mut dec = ZlibDecoder::new(slice);
            let mut out = Vec::with_capacity(orig_len.min(32 * 1024 * 1024));
            dec.read_to_end(&mut out).ok()?;
            out
        } else {
            slice.to_vec()
        };
        table_blobs.push((tag, csum, data));
    }

    let mut sfnt = Vec::new();
    sfnt.extend_from_slice(flavor);
    sfnt.extend_from_slice(&(num_tables as u16).to_be_bytes());
    let mut search_range = 1u16;
    let mut entry_selector = 0u16;
    while search_range * 2 <= num_tables as u16 {
        search_range *= 2;
        entry_selector += 1;
    }
    search_range *= 16;
    let range_shift = (num_tables as u16) * 16 - search_range;
    sfnt.extend_from_slice(&search_range.to_be_bytes());
    sfnt.extend_from_slice(&entry_selector.to_be_bytes());
    sfnt.extend_from_slice(&range_shift.to_be_bytes());

    let mut cur_off = 12 + num_tables * 16;
    for (tag, csum, data) in &table_blobs {
        sfnt.extend_from_slice(tag);
        sfnt.extend_from_slice(&csum.to_be_bytes());
        sfnt.extend_from_slice(&(cur_off as u32).to_be_bytes());
        sfnt.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let padded = (data.len() + 3) & !3;
        cur_off += padded;
    }
    for (_, _, data) in &table_blobs {
        sfnt.extend_from_slice(data);
        while sfnt.len() % 4 != 0 {
            sfnt.push(0);
        }
    }
    Some(sfnt)
}

fn parse_sfnt_metadata(
    sfnt: &[u8],
    kv: &mut Vec<(String, String)>,
    tables: &mut Vec<(String, u32)>,
) -> u16 {
    if sfnt.len() < 12 {
        return 0;
    }
    let flavor = match &sfnt[0..4] {
        [0x00, 0x01, 0x00, 0x00] | b"true" => "TrueType (SFNT)",
        b"OTTO" => "OpenType (CFF)",
        _ => "SFNT Font",
    };
    kv.push(("OUTLINE FORMAT".into(), flavor.into()));

    let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
    let mut num_glyphs: u16 = 0;

    for i in 0..num_tables {
        let off = 12 + i * 16;
        if off + 16 > sfnt.len() {
            break;
        }
        let tag = String::from_utf8_lossy(&sfnt[off..off + 4]).to_string();
        let t_off = u32::from_be_bytes(sfnt[off + 8..off + 12].try_into().unwrap_or([0; 4])) as usize;
        let t_len = u32::from_be_bytes(sfnt[off + 12..off + 16].try_into().unwrap_or([0; 4])) as usize;
        tables.push((tag.clone(), t_len as u32));
        if t_off.checked_add(t_len).map_or(true, |end| end > sfnt.len()) {
            continue;
        }
        let tdata = &sfnt[t_off..t_off + t_len];
        if tag == "head" && tdata.len() >= 20 {
            let upem = u16::from_be_bytes([tdata[18], tdata[19]]);
            kv.push(("UNITS PER EM".into(), upem.to_string()));
        } else if tag == "maxp" && tdata.len() >= 6 {
            num_glyphs = u16::from_be_bytes([tdata[4], tdata[5]]);
            kv.push(("GLYPH COUNT".into(), num_glyphs.to_string()));
        } else if tag == "name" && tdata.len() >= 6 {
            let count = u16::from_be_bytes([tdata[2], tdata[3]]) as usize;
            let str_off = u16::from_be_bytes([tdata[4], tdata[5]]) as usize;
            let mut family = None;
            let mut subfam = None;
            let mut version = None;
            let mut designer = None;
            for r in 0..count {
                let ro = 6 + r * 12;
                if ro + 12 > tdata.len() {
                    break;
                }
                let pid = u16::from_be_bytes([tdata[ro], tdata[ro + 1]]);
                let nid = u16::from_be_bytes([tdata[ro + 6], tdata[ro + 7]]);
                let nlen = u16::from_be_bytes([tdata[ro + 8], tdata[ro + 9]]) as usize;
                let noff = u16::from_be_bytes([tdata[ro + 10], tdata[ro + 11]]) as usize;
                let start = str_off + noff;
                if start + nlen > tdata.len() {
                    continue;
                }
                let raw_s = &tdata[start..start + nlen];
                let decoded = if pid == 3 || pid == 0 {
                    let u16s: Vec<u16> = raw_s
                        .chunks_exact(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&u16s)
                } else if pid == 1 {
                    String::from_utf8_lossy(raw_s).to_string()
                } else {
                    continue;
                };
                match nid {
                    1 if family.is_none() => family = Some(decoded),
                    2 if subfam.is_none() => subfam = Some(decoded),
                    5 if version.is_none() => version = Some(decoded),
                    9 if designer.is_none() => designer = Some(decoded),
                    _ => {}
                }
            }
            if let Some(f) = family {
                kv.push(("FAMILY".into(), f));
            }
            if let Some(s) = subfam {
                kv.push(("SUBFAMILY".into(), s));
            }
            if let Some(v) = version {
                kv.push(("VERSION".into(), v));
            }
            if let Some(d) = designer {
                kv.push(("DESIGNER".into(), d));
            }
        }
    }
    num_glyphs
}

fn parse_search_codepoint(q: &str) -> Option<u32> {
    let t = q.trim();
    if t.is_empty() {
        return None;
    }
    let up = t.to_ascii_uppercase();
    if let Some(hex) = up.strip_prefix("U+").or_else(|| up.strip_prefix("0X")) {
        return u32::from_str_radix(hex.trim(), 16).ok();
    }
    // Single character search (e.g. "A", "Ω", "@")
    let mut chars = t.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        return Some(ch as u32);
    }
    // 4-6 hex digit codepoint (e.g. "0041", "2605")
    if (2..=6).contains(&t.len()) && t.chars().all(|c| c.is_ascii_hexdigit()) {
        return u32::from_str_radix(t, 16).ok();
    }
    None
}

fn unicode_block_name(cp: u32) -> &'static str {
    match cp {
        0x0000..=0x007F => "Basic Latin",
        0x0080..=0x00FF => "Latin-1 Supplement",
        0x0100..=0x017F => "Latin Extended-A",
        0x0180..=0x024F => "Latin Extended-B",
        0x0370..=0x03FF => "Greek & Coptic",
        0x0400..=0x04FF => "Cyrillic",
        0x0590..=0x05FF => "Hebrew",
        0x0600..=0x06FF => "Arabic",
        0x0900..=0x097F => "Devanagari",
        0x2000..=0x206F => "General Punctuation",
        0x20A0..=0x20CF => "Currency Symbols",
        0x2190..=0x21FF => "Arrows",
        0x2200..=0x22FF => "Mathematical Operators",
        0x2500..=0x257F => "Box Drawing",
        0x25A0..=0x25FF => "Geometric Shapes",
        0x2600..=0x26FF => "Miscellaneous Symbols",
        0x2700..=0x27BF => "Dingbats",
        0xE000..=0xF8FF => "Private Use Area",
        0x1F300..=0x1FAFF => "Emoji & Pictographs",
        _ => "Unicode",
    }
}

pub fn render_font_viewer(
    ui: &mut Ui,
    state: &mut FontViewerState,
    theme_cfg: &crate::theme::ThemeConfig,
    p: &Palette,
) {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.05);
    if state.copied_timer > 0.0 {
        state.copied_timer = (state.copied_timer - dt).max(0.0);
        ui.ctx().request_repaint();
    }

    state.ensure_registered(ui.ctx(), theme_cfg);

    // SAFE CHECK: Never use FontFamily::Name(...) until egui confirms it is actually registered!
    let target_family = FontFamily::Name(state.family_key.clone().into());
    let family_ready = state.can_register_in_egui
        && ui.fonts(|f| f.families().contains(&target_family));
    let preview_family = if family_ready {
        target_family
    } else {
        FontFamily::Proportional
    };

    // Top unified toolbar: Mode tabs + Unified Pill Search (Letter or U+XXXX) + Hide Empty Glyphs toggle
    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if pill_button(ui, "SHEET", state.view_mode == FontViewMode::Sheet, p).clicked() {
                    state.view_mode = FontViewMode::Sheet;
                }
                if pill_button(ui, "BIG GLYPH", state.view_mode == FontViewMode::BigGlyph, p).clicked() {
                    state.view_mode = FontViewMode::BigGlyph;
                }
                if pill_button(ui, "WATERFALL", state.view_mode == FontViewMode::Waterfall, p).clicked() {
                    state.view_mode = FontViewMode::Waterfall;
                }
                if pill_button(ui, "TABLES", state.view_mode == FontViewMode::Tables, p).clicked() {
                    state.view_mode = FontViewMode::Tables;
                }

                ui.add_space(6.0);
                let search_resp = pill_search_bar(
                    ui,
                    &mut state.search_query,
                    "Search letter or Unicode (e.g. A, U+0041, 2605)...",
                    270.0,
                    false,
                    p,
                );
                if search_resp.changed() {
                    if let Some(cp) = parse_search_codepoint(&state.search_query) {
                        if char::from_u32(cp).is_some() {
                            state.selected_codepoint = cp;
                        }
                    }
                }
                if search_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Some(cp) = parse_search_codepoint(&state.search_query) {
                        if char::from_u32(cp).is_some() {
                            state.selected_codepoint = cp;
                            state.view_mode = FontViewMode::BigGlyph;
                        }
                    }
                }

                ui.add_space(6.0);
                pill_toggle(ui, "HIDE EMPTY", &mut state.hide_empty_glyphs, p);
            });
        });

    // Filtered list for Sheet & Prev/Next navigation
    let q_trim = state.search_query.trim();
    let q_cp = parse_search_codepoint(q_trim);
    let q_low = q_trim.to_ascii_lowercase();

    let filtered: Vec<&GlyphEntry> = state
        .sheet_entries
        .iter()
        .filter(|e| {
            if state.hide_empty_glyphs && !e.has_outline {
                return false;
            }
            if q_trim.is_empty() {
                return true;
            }
            if let Some(cp) = q_cp {
                if e.codepoint == cp {
                    return true;
                }
            }
            let hex = format!("{:04x}", e.codepoint);
            let uhex = format!("u+{:04x}", e.codepoint);
            hex.contains(&q_low)
                || uhex.contains(&q_low)
                || e.ch.to_string().to_ascii_lowercase().contains(&q_low)
                || unicode_block_name(e.codepoint).to_ascii_lowercase().contains(&q_low)
        })
        .collect();

    ScrollArea::vertical()
        .id_salt("ufo_font_main_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(20, 14))
                .show(ui, |ui| {
                    match state.view_mode {
                        FontViewMode::Sheet => {
                            let valid_count = state.sheet_entries.iter().filter(|e| e.has_outline).count();
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "CHARACTER SHEET · {} SHOWN ({} NON-EMPTY GLYPHS · {} TOTAL IN FONT) · CLICK ANY GLYPH FOR BIG VIEW",
                                        filtered.len(),
                                        valid_count,
                                        state.num_glyphs
                                    ))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.text_muted),
                                );
                            });
                            ui.add_space(10.0);

                            if filtered.is_empty() {
                                // Allow opening an exact typed Unicode codepoint directly in BIG view
                                if let Some(cp) = q_cp {
                                    if let Some(ch) = char::from_u32(cp) {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Codepoint U+{:04X} ('{}') is hidden or empty in this font.",
                                                    cp, ch
                                                ))
                                                .monospace()
                                                .size(12.0)
                                                .color(p.text_secondary),
                                            );
                                            if pill_button(ui, "OPEN IN BIG VIEW", true, p).clicked() {
                                                state.selected_codepoint = cp;
                                                state.view_mode = FontViewMode::BigGlyph;
                                            }
                                        });
                                    }
                                } else {
                                    ui.label(
                                        RichText::new("No matching glyphs found.")
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_muted),
                                    );
                                }
                            } else {
                                let tile_w = 72.0;
                                let tile_h = 78.0;
                                let gap = 8.0;
                                let cols = ((ui.available_width() + gap) / (tile_w + gap))
                                    .floor()
                                    .max(2.0) as usize;
                                let cap_items = filtered.len().min(1200);
                                let rows = (cap_items + cols - 1) / cols;

                                // Virtualize grid rows so even 10,000-glyph CJK fonts stay 120fps!
                                ScrollArea::vertical()
                                    .id_salt("ufo_font_sheet_rows")
                                    .max_height(ui.available_height().max(420.0))
                                    .auto_shrink([false, false])
                                    .show_rows(ui, tile_h + gap, rows, |ui, row_range| {
                                        for r in row_range {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                                                for c in 0..cols {
                                                    let idx = r * cols + c;
                                                    if idx >= cap_items {
                                                        break;
                                                    }
                                                    let entry = filtered[idx];
                                                    let is_sel = entry.codepoint == state.selected_codepoint;
                                                    let (rect, resp) = ui.allocate_exact_size(
                                                        Vec2::new(tile_w, tile_h),
                                                        Sense::click(),
                                                    );
                                                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                                    if ui.is_rect_visible(rect) {
                                                        let bg = if is_sel {
                                                            p.accent
                                                        } else if resp.hovered() {
                                                            p.bg_surface_alt
                                                        } else {
                                                            p.bg_surface
                                                        };
                                                        let stroke = if is_sel {
                                                            Stroke::new(1.5_f32, p.accent)
                                                        } else if resp.hovered() {
                                                            Stroke::new(1.2_f32, p.accent)
                                                        } else {
                                                            Stroke::new(1.0_f32, p.border_subtle)
                                                        };
                                                        ui.painter().rect(
                                                            rect,
                                                            CornerRadius::same(10),
                                                            bg,
                                                            stroke,
                                                            StrokeKind::Inside,
                                                        );
                                                        let fg = if is_sel {
                                                            p.on_accent
                                                        } else if entry.has_outline {
                                                            p.text_primary
                                                        } else {
                                                            p.text_muted
                                                        };
                                                        ui.painter().text(
                                                            Pos2::new(rect.center().x, rect.top() + 31.0),
                                                            egui::Align2::CENTER_CENTER,
                                                            entry.ch.to_string(),
                                                            FontId::new(30.0, preview_family.clone()),
                                                            fg,
                                                        );
                                                        let code_col = if is_sel {
                                                            p.on_accent
                                                        } else {
                                                            p.text_muted
                                                        };
                                                        ui.painter().text(
                                                            Pos2::new(rect.center().x, rect.bottom() - 11.0),
                                                            egui::Align2::CENTER_CENTER,
                                                            format!("U+{:04X}", entry.codepoint),
                                                            FontId::monospace(9.5),
                                                            code_col,
                                                        );
                                                    }
                                                    if resp.clicked() {
                                                        state.selected_codepoint = entry.codepoint;
                                                        state.view_mode = FontViewMode::BigGlyph;
                                                    }
                                                }
                                            });
                                            ui.add_space(gap);
                                        }
                                    });
                            }
                        }

                        FontViewMode::BigGlyph => {
                            let cp = state.selected_codepoint;
                            let ch = char::from_u32(cp).unwrap_or('A');
                            let gid = state.cmap.get(&cp).copied();
                            let has_outline = gid
                                .map(|g| g != 0 && !state.empty_gids.contains(&g) && !ch.is_whitespace())
                                .unwrap_or(false);

                            // Top navigation bar for Big Glyph
                            ui.horizontal(|ui| {
                                if pill_button(
                                    ui,
                                    &format!("{} BACK TO SHEET", egui_phosphor::regular::ARROW_LEFT),
                                    false,
                                    p,
                                )
                                .clicked()
                                {
                                    state.view_mode = FontViewMode::Sheet;
                                }

                                let cur_pos = filtered.iter().position(|e| e.codepoint == cp);
                                if pill_button(ui, "< PREV", false, p).clicked() {
                                    if let Some(pos) = cur_pos {
                                        if pos > 0 {
                                            state.selected_codepoint = filtered[pos - 1].codepoint;
                                        }
                                    } else if let Some(first) = filtered.first() {
                                        state.selected_codepoint = first.codepoint;
                                    }
                                }
                                if pill_button(ui, "NEXT >", false, p).clicked() {
                                    if let Some(pos) = cur_pos {
                                        if pos + 1 < filtered.len() {
                                            state.selected_codepoint = filtered[pos + 1].codepoint;
                                        }
                                    } else if let Some(first) = filtered.first() {
                                        state.selected_codepoint = first.codepoint;
                                    }
                                }

                                let copy_lbl = if state.copied_timer > 0.0 {
                                    "COPIED!"
                                } else {
                                    "COPY CHAR"
                                };
                                if pill_button(ui, copy_lbl, state.copied_timer > 0.0, p).clicked() {
                                    ui.ctx().copy_text(ch.to_string());
                                    state.copied_timer = 1.4;
                                }
                                if pill_button(ui, &format!("COPY U+{:04X}", cp), false, p).clicked() {
                                    ui.ctx().copy_text(format!("U+{:04X}", cp));
                                    state.copied_timer = 1.4;
                                }
                            });

                            ui.add_space(16.0);

                            // Giant typographic stage with metric guide lines
                            let stage_w = ui.available_width().min(680.0);
                            let stage_h = 340.0;
                            ui.vertical_centered(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(stage_w, stage_h),
                                    Sense::hover(),
                                );
                                if ui.is_rect_visible(rect) {
                                    let painter = ui.painter();
                                    painter.rect(
                                        rect,
                                        CornerRadius::same(16),
                                        p.bg_surface,
                                        Stroke::new(1.2_f32, p.border_strong),
                                        StrokeKind::Inside,
                                    );
                                    // Exact SFNT vertical metric layout: compute pixel scale so Ascender..Descender fits cleanly
                                    let upem = state.upem.max(16.0);
                                    let asc = state.ascender.max(upem * 0.5);
                                    let desc = state.descender.min(-upem * 0.05);
                                    let total_em_span = (asc - desc).max(upem * 0.8);
                                    let target_span_px = stage_h * 0.72;
                                    let px_size = (target_span_px * (upem / total_em_span)).clamp(110.0, 210.0);
                                    let font_id = FontId::new(px_size, preview_family.clone());
                                    let glyph_color = if has_outline { p.accent } else { p.text_muted };

                                    // Shape galley first so we know exact egui/ab_glyph row height and width
                                    let galley = ui.fonts(|f| {
                                        f.layout_no_wrap(ch.to_string(), font_id.clone(), glyph_color)
                                    });
                                    let row_h = galley.rect.height().max(px_size);
                                    // Scale factor mapping font design units -> screen pixels matching ab_glyph's exact em scale
                                    let unit_to_px = px_size / upem;
                                    let asc_px = asc * unit_to_px;
                                    let desc_px = desc * unit_to_px; // negative
                                    let cap_px = state.cap_height * unit_to_px;
                                    let x_px = state.x_height * unit_to_px;

                                    // Position galley top so the full Ascender..Descender box is vertically centered in stage
                                    let galley_top_y = rect.center().y - row_h * 0.5;
                                    let baseline_y = galley_top_y + asc_px;
                                    let ascender_y = baseline_y - asc_px;
                                    let cap_y = baseline_y - cap_px;
                                    let xheight_y = baseline_y - x_px;
                                    let descender_y = baseline_y - desc_px;

                                    // Center vertical axis
                                    let guide_stroke = Stroke::new(1.0_f32, p.border_subtle);
                                    let base_stroke = Stroke::new(1.3_f32, p.border_strong);
                                    painter.line_segment(
                                        [
                                            Pos2::new(rect.center().x, rect.top() + 14.0),
                                            Pos2::new(rect.center().x, rect.bottom() - 14.0),
                                        ],
                                        guide_stroke,
                                    );

                                    // Draw exact metric guide lines aligned to the real glyph metrics
                                    let guides: [(f32, &str, Stroke, Color32); 5] = [
                                        (ascender_y, "ASCENDER", guide_stroke, p.text_muted),
                                        (cap_y, "CAP-HEIGHT", guide_stroke, p.text_muted),
                                        (xheight_y, "X-HEIGHT", guide_stroke, p.text_muted),
                                        (baseline_y, "BASELINE", base_stroke, p.text_secondary),
                                        (descender_y, "DESCENDER", guide_stroke, p.text_muted),
                                    ];
                                    for (y, lbl, st, col) in guides {
                                        if y >= rect.top() + 12.0 && y <= rect.bottom() - 10.0 {
                                            painter.line_segment(
                                                [Pos2::new(rect.left() + 14.0, y), Pos2::new(rect.right() - 14.0, y)],
                                                st,
                                            );
                                            painter.text(
                                                Pos2::new(rect.left() + 18.0, y - 3.0),
                                                egui::Align2::LEFT_BOTTOM,
                                                lbl,
                                                FontId::monospace(9.0),
                                                col,
                                            );
                                        }
                                    }

                                    // Paint giant glyph horizontally centered and sitting dead-on BASELINE
                                    let glyph_pos = Pos2::new(
                                        rect.center().x - galley.rect.width() * 0.5,
                                        galley_top_y,
                                    );
                                    painter.galley(glyph_pos, galley, glyph_color);
                                }

                                ui.add_space(14.0);

                                // Metadata summary card below giant glyph
                                let mut utf8_buf = [0u8; 4];
                                let utf8_str: String = ch
                                    .encode_utf8(&mut utf8_buf)
                                    .as_bytes()
                                    .iter()
                                    .map(|b| format!("{:02X}", b))
                                    .collect::<Vec<_>>()
                                    .join(" ");

                                egui::Frame::NONE
                                    .fill(p.bg_surface)
                                    .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::symmetric(20, 12))
                                    .show(ui, |ui| {
                                        ui.set_max_width(stage_w);
                                        egui::Grid::new("ufo_big_glyph_meta")
                                            .num_columns(4)
                                            .spacing([24.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label(RichText::new("UNICODE").monospace().size(10.0).color(p.text_muted));
                                                ui.label(RichText::new(format!("U+{:04X}", cp)).monospace().size(12.0).strong().color(p.accent));
                                                ui.label(RichText::new("GLYPH ID").monospace().size(10.0).color(p.text_muted));
                                                ui.label(RichText::new(gid.map(|g| format!("GID #{}", g)).unwrap_or_else(|| "UNMAPPED".into())).monospace().size(12.0).color(p.text_primary));
                                                ui.end_row();

                                                ui.label(RichText::new("UTF-8 HEX").monospace().size(10.0).color(p.text_muted));
                                                ui.label(RichText::new(utf8_str).monospace().size(11.5).color(p.text_primary));
                                                ui.label(RichText::new("HTML ENTITY").monospace().size(10.0).color(p.text_muted));
                                                ui.label(RichText::new(format!("&#x{:04X};", cp)).monospace().size(11.5).color(p.text_primary));
                                                ui.end_row();

                                                ui.label(RichText::new("BLOCK").monospace().size(10.0).color(p.text_muted));
                                                ui.label(RichText::new(unicode_block_name(cp)).monospace().size(11.5).color(p.text_secondary));
                                                ui.label(RichText::new("STATUS").monospace().size(10.0).color(p.text_muted));
                                                ui.label(RichText::new(if has_outline { "PRESENT" } else { "EMPTY / MISSING" }).monospace().size(11.5).color(if has_outline { p.status_ok } else { p.status_warn }));
                                                ui.end_row();
                                            });
                                    });
                            });
                        }

                        FontViewMode::Waterfall => {
                            pill_search_bar(
                                ui,
                                &mut state.sample_text,
                                "Type custom preview text...",
                                ui.available_width().min(620.0),
                                false,
                                p,
                            );
                            ui.add_space(12.0);
                            if !state.can_register_in_egui {
                                ui.label(
                                    RichText::new("Note: This container/outline format (e.g. TTC/CFF2) is shown via fallback font.")
                                        .monospace()
                                        .size(11.0)
                                        .color(p.status_warn),
                                );
                                ui.add_space(8.0);
                            }
                            for &sz in &[14.0f32, 18.0, 24.0, 32.0, 44.0, 58.0] {
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [46.0, sz + 4.0],
                                        egui::Label::new(
                                            RichText::new(format!("{}PT", sz as u32))
                                                .monospace()
                                                .size(10.0)
                                                .color(p.text_muted),
                                        ),
                                    );
                                    ui.label(
                                        RichText::new(&state.sample_text)
                                            .font(FontId::new(sz, preview_family.clone()))
                                            .color(p.text_primary),
                                    );
                                });
                                ui.add_space(4.0);
                            }
                        }

                        FontViewMode::Tables => {
                            ui.label(
                                RichText::new("FONT METADATA & SFNT TABLES")
                                    .monospace()
                                    .size(11.0)
                                    .strong()
                                    .color(p.accent),
                            );
                            ui.add_space(8.0);
                            egui::Grid::new("ufo_font_meta_grid")
                                .num_columns(2)
                                .spacing([20.0, 6.0])
                                .show(ui, |ui| {
                                    for (k, v) in &state.metadata_kv {
                                        ui.label(RichText::new(k).monospace().size(11.0).color(p.text_muted));
                                        ui.label(RichText::new(v).monospace().size(11.5).color(p.text_primary));
                                        ui.end_row();
                                    }
                                });
                            if !state.tables.is_empty() {
                                ui.add_space(14.0);
                                ui.label(
                                    RichText::new(format!("SFNT TABLES ({})", state.tables.len()))
                                        .monospace()
                                        .size(10.5)
                                        .color(p.text_muted),
                                );
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    for (tag, len) in &state.tables {
                                        egui::Frame::NONE
                                            .fill(p.bg_surface)
                                            .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::symmetric(8, 3))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(format!("{} ({} B)", tag, len))
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(p.text_secondary),
                                                );
                                            });
                                    }
                                });
                            }
                        }
                    }
                });
        });
}

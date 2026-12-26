use crate::detector::BinaryKind;
use crate::spring::track_tooltip;
use crate::theme::Palette;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use std::io::Cursor;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryViewTab {
    Structure,
    HexDump,
    Strings,
}

#[derive(Debug, Clone)]
pub struct BinarySection {
    pub name: String,
    pub virtual_addr: u64,
    pub virtual_size: u64,
    pub raw_offset: u64,
    pub raw_size: u64,
    pub flags: String,
    pub entropy: f32,
}

#[derive(Debug, Clone)]
pub struct PackageEntry {
    pub name: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct BinaryStringItem {
    pub offset: usize,
    pub text: String,
}

pub struct BinaryViewerState {
    pub path: PathBuf,
    pub kind: BinaryKind,
    pub format_name: String,
    pub raw_bytes: Vec<u8>,
    pub total_file_size: u64,
    pub active_tab: BinaryViewTab,

    // Parsed structural summary
    pub summary_kv: Vec<(String, String)>,
    pub sections: Vec<BinarySection>,
    pub symbols_or_imports: Vec<String>,
    pub package_entries: Vec<PackageEntry>,
    pub package_search: String,
    pub selected_package_entry: Option<usize>,
    pub selected_package_preview: Option<String>,

    // Hex dump controls
    pub hex_jump_input: String,
    pub hex_scroll_to_row: Option<usize>,
    pub hex_search_input: String,
    pub hex_match_offsets: Vec<usize>,
    pub hex_active_match: usize,

    // Strings extractor
    pub strings_min_len: usize,
    pub strings_search: String,
    pub extracted_strings: Vec<BinaryStringItem>,
}

impl BinaryViewerState {
    pub fn load(path: &Path, kind: BinaryKind, format_name: String) -> Self {
        let total_file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        // Cap in-memory raw bytes at 32 MB so huge executables/installers open instantaneously
        const MAX_LOAD: usize = 32 * 1024 * 1024;
        let raw_bytes = match std::fs::File::open(path) {
            Ok(mut f) => {
                use std::io::Read;
                let cap = (total_file_size as usize).min(MAX_LOAD);
                let mut buf = Vec::with_capacity(cap);
                let _ = f.take(MAX_LOAD as u64).read_to_end(&mut buf);
                buf
            }
            Err(_) => Vec::new(),
        };

        let mut summary_kv: Vec<(String, String)> = Vec::new();
        let mut sections: Vec<BinarySection> = Vec::new();
        let mut symbols_or_imports: Vec<String> = Vec::new();
        let mut package_entries: Vec<PackageEntry> = Vec::new();

        summary_kv.push(("FORMAT".into(), format_name.clone()));
        summary_kv.push(("FILE SIZE".into(), format_size(total_file_size)));
        summary_kv.push((
            "OVERALL ENTROPY".into(),
            format!("{:.3} bits/byte", shannon_entropy(&raw_bytes)),
        ));
        if raw_bytes.len() >= 16 {
            let magic_hex: String = raw_bytes[..16]
                .iter()
                .map(|b| format!("{:02X}", b))
                .collect::<Vec<_>>()
                .join(" ");
            summary_kv.push(("MAGIC HEADER".into(), magic_hex));
        }

        // Dispatch deep structural parser based on magic bytes & kind
        if raw_bytes.starts_with(b"MZ") && raw_bytes.len() >= 64 {
            parse_pe(&raw_bytes, &mut summary_kv, &mut sections, &mut symbols_or_imports);
        } else if raw_bytes.starts_with(b"\x7FELF") && raw_bytes.len() >= 52 {
            parse_elf(&raw_bytes, &mut summary_kv, &mut sections);
        } else if is_macho(&raw_bytes) {
            parse_macho(&raw_bytes, &mut summary_kv);
        } else if raw_bytes.starts_with(b"\0asm") && raw_bytes.len() >= 8 {
            parse_wasm(&raw_bytes, &mut summary_kv, &mut sections, &mut symbols_or_imports);
        } else if raw_bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) && raw_bytes.len() >= 10 {
            parse_java_class(&raw_bytes, &mut summary_kv);
        } else if raw_bytes.starts_with(b"!<arch>\n") {
            parse_ar_archive(&raw_bytes, &mut summary_kv, &mut package_entries);
        } else if raw_bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
            parse_zip_package(&raw_bytes, &mut summary_kv, &mut package_entries);
        } else if matches!(kind, BinaryKind::PythonBytecode) && raw_bytes.len() >= 16 {
            parse_pyc(&raw_bytes, &mut summary_kv);
        } else if raw_bytes.starts_with(b"Microsoft C/C++ MSF") {
            summary_kv.push(("PDB CONTAINER".into(), "Microsoft MSF 7.0 Debug Program Database".into()));
        } else if raw_bytes.starts_with(&[0xED, 0xAB, 0xEE, 0xDB]) {
            summary_kv.push(("PACKAGE".into(), "Red Hat RPM Package (Lead Header Verified)".into()));
        }

        let extracted_strings = extract_ascii_strings(&raw_bytes, 6, 8000);

        Self {
            path: path.to_path_buf(),
            kind,
            format_name,
            raw_bytes,
            total_file_size,
            active_tab: BinaryViewTab::Structure,
            summary_kv,
            sections,
            symbols_or_imports,
            package_entries,
            package_search: String::new(),
            selected_package_entry: None,
            selected_package_preview: None,
            hex_jump_input: String::new(),
            hex_scroll_to_row: None,
            hex_search_input: String::new(),
            hex_match_offsets: Vec::new(),
            hex_active_match: 0,
            strings_min_len: 6,
            strings_search: String::new(),
            extracted_strings,
        }
    }

    pub fn re_extract_strings(&mut self) {
        self.extracted_strings = extract_ascii_strings(&self.raw_bytes, self.strings_min_len, 8000);
    }

    pub fn run_hex_search(&mut self) {
        self.hex_match_offsets.clear();
        self.hex_active_match = 0;
        let q = self.hex_search_input.trim();
        if q.is_empty() {
            return;
        }
        // If starts with 0x or all hex pairs separated by spaces, search bytes; else ASCII
        let needle: Vec<u8> = if let Some(stripped) = q.strip_prefix("0x") {
            parse_hex_bytes(stripped).unwrap_or_else(|| q.as_bytes().to_vec())
        } else if q.len() >= 2 && q.split_whitespace().all(|t| t.len() == 2 && u8::from_str_radix(t, 16).is_ok()) {
            q.split_whitespace()
                .filter_map(|t| u8::from_str_radix(t, 16).ok())
                .collect()
        } else {
            q.as_bytes().to_vec()
        };
        if needle.is_empty() || needle.len() > self.raw_bytes.len() {
            return;
        }
        for i in 0..=self.raw_bytes.len() - needle.len() {
            if &self.raw_bytes[i..i + needle.len()] == needle.as_slice() {
                self.hex_match_offsets.push(i);
                if self.hex_match_offsets.len() >= 1000 {
                    break;
                }
            }
        }
        if let Some(&first) = self.hex_match_offsets.first() {
            self.hex_scroll_to_row = Some(first / 16);
        }
    }

    pub fn preview_zip_entry(&mut self, idx: usize) {
        self.selected_package_entry = Some(idx);
        let Some(entry) = self.package_entries.get(idx) else {
            self.selected_package_preview = None;
            return;
        };
        if entry.is_dir {
            self.selected_package_preview = Some("(Directory entry)".into());
            return;
        }
        if self.raw_bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
            if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(&self.raw_bytes)) {
                if let Ok(mut file) = archive.by_name(&entry.name) {
                    use std::io::Read;
                    let mut buf = Vec::new();
                    let _ = file.take(64 * 1024).read_to_end(&mut buf);
                    if buf.iter().take(512).filter(|&&b| b == 0).count() == 0 {
                        let s = String::from_utf8_lossy(&buf).into_owned();
                        self.selected_package_preview = Some(s);
                    } else {
                        let mut hex = String::new();
                        for (row, chunk) in buf.chunks(16).take(64).enumerate() {
                            hex.push_str(&format!("{:06X}: ", row * 16));
                            for b in chunk {
                                hex.push_str(&format!("{:02X} ", b));
                            }
                            hex.push('\n');
                        }
                        self.selected_package_preview = Some(format!(
                            "Binary entry ({} bytes) — first {} bytes:\n\n{}",
                            entry.uncompressed_size,
                            buf.len().min(1024),
                            hex
                        ));
                    }
                    return;
                }
            }
        }
        self.selected_package_preview = Some(format!(
            "Entry: {}\nSize: {}",
            entry.name,
            format_size(entry.uncompressed_size)
        ));
    }
}

fn parse_hex_bytes(s: &str) -> Option<Vec<u8>> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() % 2 != 0 || clean.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        out.push(u8::from_str_radix(&clean[i..i + 2], 16).ok()?);
    }
    Some(out)
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB ({} B)", bytes as f64 / 1024.0, bytes)
    } else {
        format!("{:.2} MB ({} B)", bytes as f64 / (1024.0 * 1024.0), bytes)
    }
}

fn shannon_entropy(data: &[u8]) -> f32 {
    if data.is_empty() {
        return 0.0;
    }
    let mut counts = [0u64; 256];
    let step = (data.len() / 262_144).max(1);
    let mut total = 0u64;
    for &b in data.iter().step_by(step) {
        counts[b as usize] += 1;
        total += 1;
    }
    let tf = total as f64;
    let mut ent = 0.0f64;
    for &c in &counts {
        if c > 0 {
            let p = c as f64 / tf;
            ent -= p * p.log2();
        }
    }
    ent as f32
}

fn read_u16_le(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn read_u32_le(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn read_u64_le(b: &[u8], off: usize) -> Option<u64> {
    b.get(off..off + 8)
        .map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

fn parse_pe(
    b: &[u8],
    kv: &mut Vec<(String, String)>,
    sections: &mut Vec<BinarySection>,
    imports: &mut Vec<String>,
) {
    let Some(pe_off) = read_u32_le(b, 0x3C).map(|v| v as usize) else { return };
    if b.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
        kv.push(("SUBTYPE".into(), "DOS MZ Executable (No PE Header)".into()));
        return;
    }
    let machine = read_u16_le(b, pe_off + 4).unwrap_or(0);
    let num_sections = read_u16_le(b, pe_off + 6).unwrap_or(0);
    let timestamp = read_u32_le(b, pe_off + 8).unwrap_or(0);
    let opt_size = read_u16_le(b, pe_off + 20).unwrap_or(0) as usize;
    let chars = read_u16_le(b, pe_off + 22).unwrap_or(0);

    let arch = match machine {
        0x014C => "x86 (32-bit)",
        0x8664 => "x86_64 (AMD64)",
        0xAA64 => "ARM64 (AArch64)",
        0x01C0 | 0x01C4 => "ARM (32-bit)",
        _ => "Other / Unknown",
    };
    let is_dll = (chars & 0x2000) != 0;
    kv.push(("ARCHITECTURE".into(), format!("{} (0x{:04X})", arch, machine)));
    kv.push(("IMAGE KIND".into(), if is_dll { "Dynamic-Link Library (DLL)" } else { "Executable (EXE)" }.into()));
    kv.push(("SECTIONS".into(), num_sections.to_string()));
    kv.push(("COFF TIMESTAMP".into(), format!("0x{:08X}", timestamp)));

    let opt_off = pe_off + 24;
    if opt_size >= 24 {
        let opt_magic = read_u16_le(b, opt_off).unwrap_or(0);
        let is_pe64 = opt_magic == 0x20B;
        kv.push(("PE FORMAT".into(), if is_pe64 { "PE32+ (64-bit)" } else { "PE32 (32-bit)" }.into()));
        if let Some(ep) = read_u32_le(b, opt_off + 16) {
            kv.push(("ENTRY POINT RVA".into(), format!("0x{:08X}", ep)));
        }
        if let Some(sub) = read_u16_le(b, opt_off + 68) {
            let sub_name = match sub {
                1 => "Native Driver",
                2 => "Windows GUI",
                3 => "Windows Console (CUI)",
                10 => "EFI Application",
                _ => "Other",
            };
            kv.push(("SUBSYSTEM".into(), format!("{} ({})", sub_name, sub)));
        }
    }

    let sec_base = opt_off + opt_size;
    for i in 0..(num_sections as usize).min(64) {
        let off = sec_base + i * 40;
        if off + 40 > b.len() {
            break;
        }
        let raw_name = &b[off..off + 8];
        let name = String::from_utf8_lossy(raw_name)
            .trim_end_matches('\0')
            .to_string();
        let vsize = read_u32_le(b, off + 8).unwrap_or(0) as u64;
        let vaddr = read_u32_le(b, off + 12).unwrap_or(0) as u64;
        let rsize = read_u32_le(b, off + 16).unwrap_or(0) as u64;
        let roff = read_u32_le(b, off + 20).unwrap_or(0) as u64;
        let sflags = read_u32_le(b, off + 36).unwrap_or(0);
        let mut fl = String::new();
        if sflags & 0x4000_0000 != 0 { fl.push('R'); }
        if sflags & 0x8000_0000 != 0 { fl.push('W'); }
        if sflags & 0x2000_0000 != 0 { fl.push('X'); }
        if fl.is_empty() { fl.push('-'); }
        let slice = b
            .get(roff as usize..(roff + rsize).min(b.len() as u64) as usize)
            .unwrap_or(&[]);
        sections.push(BinarySection {
            name,
            virtual_addr: vaddr,
            virtual_size: vsize,
            raw_offset: roff,
            raw_size: rsize,
            flags: fl,
            entropy: shannon_entropy(slice),
        });
    }

    // Heuristic DLL import scan (fast & safe across packed/unpacked PE files)
    let mut dlls = std::collections::BTreeSet::new();
    for item in extract_ascii_strings(b, 5, 4000) {
        let lower = item.text.to_ascii_lowercase();
        if (lower.ends_with(".dll") || lower.ends_with(".sys"))
            && item.text.len() <= 48
            && item.text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            dlls.insert(item.text);
        }
    }
    for d in dlls.into_iter().take(120) {
        imports.push(d);
    }
}

fn parse_elf(b: &[u8], kv: &mut Vec<(String, String)>, sections: &mut Vec<BinarySection>) {
    let is_64 = b[4] == 2;
    let is_le = b[5] == 1;
    kv.push(("CLASS".into(), if is_64 { "ELF64" } else { "ELF32" }.into()));
    kv.push(("ENDIANNESS".into(), if is_le { "Little Endian" } else { "Big Endian" }.into()));
    if !is_le {
        return;
    }
    let e_type = read_u16_le(b, 16).unwrap_or(0);
    let e_machine = read_u16_le(b, 18).unwrap_or(0);
    let type_str = match e_type {
        1 => "Relocatable (.o)",
        2 => "Executable",
        3 => "Shared Object / PIE (.so)",
        4 => "Core Dump",
        _ => "Other",
    };
    let arch_str = match e_machine {
        0x03 => "x86",
        0x28 => "ARM",
        0x3E => "x86_64",
        0xB7 => "AArch64",
        0xF3 => "RISC-V",
        _ => "Other",
    };
    kv.push(("ELF TYPE".into(), type_str.into()));
    kv.push(("ARCHITECTURE".into(), format!("{} (0x{:02X})", arch_str, e_machine)));

    if is_64 && b.len() >= 64 {
        let entry = read_u64_le(b, 24).unwrap_or(0);
        let shoff = read_u64_le(b, 40).unwrap_or(0) as usize;
        let shentsize = read_u16_le(b, 58).unwrap_or(0) as usize;
        let shnum = read_u16_le(b, 60).unwrap_or(0) as usize;
        let shstrndx = read_u16_le(b, 62).unwrap_or(0) as usize;
        kv.push(("ENTRY POINT".into(), format!("0x{:016X}", entry)));
        kv.push(("SECTIONS".into(), shnum.to_string()));

        // Find string table for section names
        let strtab_slice: &[u8] = if shstrndx < shnum && shentsize >= 64 {
            let st_hdr = shoff + shstrndx * shentsize;
            let st_off = read_u64_le(b, st_hdr + 24).unwrap_or(0) as usize;
            let st_sz = read_u64_le(b, st_hdr + 32).unwrap_or(0) as usize;
            b.get(st_off..(st_off + st_sz).min(b.len())).unwrap_or(&[])
        } else {
            &[]
        };

        for i in 0..shnum.min(64) {
            let off = shoff + i * shentsize;
            if off + 64 > b.len() {
                break;
            }
            let name_off = read_u32_le(b, off).unwrap_or(0) as usize;
            let name = if name_off < strtab_slice.len() {
                let end = strtab_slice[name_off..]
                    .iter()
                    .position(|&c| c == 0)
                    .map(|p| name_off + p)
                    .unwrap_or(strtab_slice.len());
                String::from_utf8_lossy(&strtab_slice[name_off..end]).into_owned()
            } else {
                format!("sec_{}", i)
            };
            let sflags = read_u64_le(b, off + 8).unwrap_or(0);
            let saddr = read_u64_le(b, off + 16).unwrap_or(0);
            let soff = read_u64_le(b, off + 24).unwrap_or(0);
            let ssize = read_u64_le(b, off + 32).unwrap_or(0);
            let mut fl = String::new();
            if sflags & 0x2 != 0 { fl.push('A'); }
            if sflags & 0x1 != 0 { fl.push('W'); }
            if sflags & 0x4 != 0 { fl.push('X'); }
            if fl.is_empty() { fl.push('-'); }
            let slice = b
                .get(soff as usize..(soff + ssize).min(b.len() as u64) as usize)
                .unwrap_or(&[]);
            sections.push(BinarySection {
                name: if name.is_empty() { "(null)".into() } else { name },
                virtual_addr: saddr,
                virtual_size: ssize,
                raw_offset: soff,
                raw_size: ssize,
                flags: fl,
                entropy: shannon_entropy(slice),
            });
        }
    }
}

fn is_macho(b: &[u8]) -> bool {
    if b.len() < 4 {
        return false;
    }
    matches!(
        &b[0..4],
        [0xFE, 0xED, 0xFA, 0xCE]
            | [0xFE, 0xED, 0xFA, 0xCF]
            | [0xCE, 0xFA, 0xED, 0xFE]
            | [0xCF, 0xFA, 0xED, 0xFE]
            | [0xCA, 0xFE, 0xBA, 0xBF]
    )
}

fn parse_macho(b: &[u8], kv: &mut Vec<(String, String)>) {
    let magic = &b[0..4];
    let label = match magic {
        [0xCF, 0xFA, 0xED, 0xFE] | [0xFE, 0xED, 0xFA, 0xCF] => "Mach-O 64-bit",
        [0xCE, 0xFA, 0xED, 0xFE] | [0xFE, 0xED, 0xFA, 0xCE] => "Mach-O 32-bit",
        _ => "Mach-O Universal Fat Binary",
    };
    kv.push(("MACHO KIND".into(), label.into()));
    if b.len() >= 28 && matches!(magic, [0xCF, 0xFA, 0xED, 0xFE] | [0xCE, 0xFA, 0xED, 0xFE]) {
        let cputype = read_u32_le(b, 4).unwrap_or(0);
        let arch = match cputype {
            0x0100_0007 => "x86_64",
            0x0100_000C => "ARM64 (Apple Silicon)",
            0x0000_0007 => "x86",
            _ => "Other",
        };
        let ncmds = read_u32_le(b, 16).unwrap_or(0);
        kv.push(("CPU ARCH".into(), arch.into()));
        kv.push(("LOAD COMMANDS".into(), ncmds.to_string()));
    }
}

fn read_leb128(b: &[u8], pos: &mut usize) -> Option<u64> {
    let mut res = 0u64;
    let mut shift = 0u32;
    while *pos < b.len() && shift < 64 {
        let byte = b[*pos];
        *pos += 1;
        res |= ((byte & 0x7F) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Some(res);
        }
        shift += 7;
    }
    None
}

fn parse_wasm(
    b: &[u8],
    kv: &mut Vec<(String, String)>,
    sections: &mut Vec<BinarySection>,
    exports: &mut Vec<String>,
) {
    let ver = read_u32_le(b, 4).unwrap_or(1);
    kv.push(("WASM VERSION".into(), ver.to_string()));
    let mut pos = 8usize;
    while pos < b.len() {
        let sec_id = b[pos];
        pos += 1;
        let Some(sec_len) = read_leb128(b, &mut pos).map(|v| v as usize) else { break };
        let sec_start = pos;
        let sec_end = (pos + sec_len).min(b.len());
        let sec_name = match sec_id {
            0 => "Custom",
            1 => "Type",
            2 => "Import",
            3 => "Function",
            4 => "Table",
            5 => "Memory",
            6 => "Global",
            7 => "Export",
            8 => "Start",
            9 => "Element",
            10 => "Code",
            11 => "Data",
            12 => "DataCount",
            _ => "Unknown",
        };
        sections.push(BinarySection {
            name: sec_name.to_string(),
            virtual_addr: 0,
            virtual_size: sec_len as u64,
            raw_offset: sec_start as u64,
            raw_size: sec_len as u64,
            flags: format!("ID {}", sec_id),
            entropy: shannon_entropy(&b[sec_start..sec_end]),
        });
        if sec_id == 7 {
            // Parse WASM Export section
            let mut ep = sec_start;
            if let Some(cnt) = read_leb128(b, &mut ep) {
                for _ in 0..cnt.min(200) {
                    let Some(nlen) = read_leb128(b, &mut ep).map(|v| v as usize) else { break };
                    if ep + nlen + 1 > sec_end { break; }
                    let name = String::from_utf8_lossy(&b[ep..ep + nlen]).into_owned();
                    ep += nlen;
                    let ekind = b[ep];
                    ep += 1;
                    let _idx = read_leb128(b, &mut ep);
                    let kstr = match ekind {
                        0 => "fn",
                        1 => "table",
                        2 => "mem",
                        3 => "global",
                        _ => "sym",
                    };
                    exports.push(format!("[{}] {}", kstr, name));
                }
            }
        }
        pos = sec_end;
    }
    kv.push(("WASM SECTIONS".into(), sections.len().to_string()));
    kv.push(("EXPORTS".into(), exports.len().to_string()));
}

fn parse_java_class(b: &[u8], kv: &mut Vec<(String, String)>) {
    let minor = u16::from_be_bytes([b[4], b[5]]);
    let major = u16::from_be_bytes([b[6], b[7]]);
    let cp_count = u16::from_be_bytes([b[8], b[9]]);
    let java_ver = match major {
        45 => "Java 1.1",
        49 => "Java 5",
        50 => "Java 6",
        51 => "Java 7",
        52 => "Java 8",
        55 => "Java 11",
        61 => "Java 17",
        65 => "Java 21",
        66 => "Java 22",
        67 => "Java 23",
        _ => "JVM Bytecode",
    };
    kv.push(("CLASS VERSION".into(), format!("{}.{} ({})", major, minor, java_ver)));
    kv.push(("CONSTANT POOL".into(), format!("{} entries", cp_count)));
}

fn parse_pyc(b: &[u8], kv: &mut Vec<(String, String)>) {
    let magic = read_u16_le(b, 0).unwrap_or(0);
    let py_ver = match magic {
        3413 => "Python 3.8",
        3425 => "Python 3.9",
        3439 => "Python 3.10",
        3495 => "Python 3.11",
        3531 => "Python 3.12",
        3571 => "Python 3.13",
        _ => "Python Bytecode",
    };
    kv.push(("PYC MAGIC".into(), format!("{} ({})", magic, py_ver)));
}

fn parse_ar_archive(b: &[u8], kv: &mut Vec<(String, String)>, entries: &mut Vec<PackageEntry>) {
    let mut pos = 8usize;
    while pos + 60 <= b.len() {
        let name = String::from_utf8_lossy(&b[pos..pos + 16]).trim().trim_end_matches('/').to_string();
        let size_str = String::from_utf8_lossy(&b[pos + 48..pos + 58]).trim().to_string();
        let sz = size_str.parse::<u64>().unwrap_or(0);
        entries.push(PackageEntry {
            name,
            compressed_size: sz,
            uncompressed_size: sz,
            is_dir: false,
        });
        pos += 60 + sz as usize;
        if pos % 2 == 1 {
            pos += 1;
        }
        if entries.len() >= 2000 {
            break;
        }
    }
    kv.push(("ARCHIVE MEMBERS".into(), entries.len().to_string()));
}

fn parse_zip_package(b: &[u8], kv: &mut Vec<(String, String)>, entries: &mut Vec<PackageEntry>) {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(b)) else {
        return;
    };
    let count = archive.len();
    let mut total_uncomp = 0u64;
    for i in 0..count.min(4000) {
        if let Ok(f) = archive.by_index(i) {
            total_uncomp += f.size();
            entries.push(PackageEntry {
                name: f.name().to_string(),
                compressed_size: f.compressed_size(),
                uncompressed_size: f.size(),
                is_dir: f.is_dir(),
            });
        }
    }
    kv.push(("PACKAGE ENTRIES".into(), count.to_string()));
    kv.push(("UNCOMPRESSED".into(), format_size(total_uncomp)));
}

fn extract_ascii_strings(data: &[u8], min_len: usize, limit: usize) -> Vec<BinaryStringItem> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, &b) in data.iter().enumerate() {
        if (0x20..=0x7E).contains(&b) {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(st) = start.take() {
            if i - st >= min_len {
                let text = String::from_utf8_lossy(&data[st..i]).into_owned();
                out.push(BinaryStringItem { offset: st, text });
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    if let Some(st) = start {
        if data.len() - st >= min_len && out.len() < limit {
            out.push(BinaryStringItem {
                offset: st,
                text: String::from_utf8_lossy(&data[st..]).into_owned(),
            });
        }
    }
    out
}

pub fn render_binary_viewer(ui: &mut Ui, state: &mut BinaryViewerState, p: &Palette) {
    // Top sub-bar: STRUCTURE / HEX DUMP / STRINGS switcher
    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(14, 8))
        .stroke(Stroke::new(1.0, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let struct_lbl = if !state.package_entries.is_empty() {
                    format!("{} PACKAGE ({})", egui_phosphor::regular::FOLDER_OPEN, state.package_entries.len())
                } else {
                    format!("{} STRUCTURE", egui_phosphor::regular::INFO)
                };
                for (tab, lbl, tip) in [
                    (BinaryViewTab::Structure, struct_lbl, "VIEW BINARY HEADERS, SECTIONS & PACKAGE CONTENTS"),
                    (BinaryViewTab::HexDump, format!("{} HEX DUMP", egui_phosphor::regular::CODE), "INSPECT RAW HEXADECIMAL & ASCII BYTES"),
                    (
                        BinaryViewTab::Strings,
                        format!("{} STRINGS ({})", egui_phosphor::regular::MAGNIFYING_GLASS, state.extracted_strings.len()),
                        "BROWSE & SEARCH EXTRACTED PRINTABLE STRINGS",
                    ),
                ] {
                    let active = state.active_tab == tab;
                    let btn = egui::Button::new(
                        RichText::new(lbl)
                            .size(11.0)
                            .strong()
                            .color(if active { p.on_accent } else { p.text_primary }),
                    )
                    .fill(if active { p.accent } else { p.bg_surface_alt })
                    .stroke(Stroke::new(1.0, if active { p.accent } else { p.border_subtle }))
                    .corner_radius(CornerRadius::same(14));
                    let resp = ui.add(btn).on_hover_cursor(CursorIcon::PointingHand);
                    track_tooltip(&resp, tip);
                    if resp.clicked() {
                        state.active_tab = tab;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}  ·  {}",
                            state.format_name.to_uppercase(),
                            format_size(state.total_file_size)
                        ))
                        .monospace()
                        .size(10.5)
                        .color(p.text_secondary),
                    );
                });
            });
        });

    match state.active_tab {
        BinaryViewTab::Structure => render_structure_tab(ui, state, p),
        BinaryViewTab::HexDump => render_hex_tab(ui, state, p),
        BinaryViewTab::Strings => render_strings_tab(ui, state, p),
    }
}

fn render_structure_tab(ui: &mut Ui, state: &mut BinaryViewerState, p: &Palette) {
    ScrollArea::vertical()
        .id_salt(("bin_struct_scroll", &state.path))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(20, 16))
                .show(ui, |ui| {
                    // Header summary cards
                    ui.label(
                        RichText::new("BINARY HEADER & METADATA")
                            .monospace()
                            .size(11.0)
                            .strong()
                            .color(p.accent),
                    );
                    ui.add_space(6.0);
                    egui::Grid::new(("bin_kv_grid", &state.path))
                        .num_columns(2)
                        .spacing([18.0, 6.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for (k, v) in &state.summary_kv {
                                ui.label(RichText::new(k).monospace().size(11.0).color(p.text_secondary));
                                ui.label(RichText::new(v).monospace().size(11.5).color(p.text_primary));
                                ui.end_row();
                            }
                        });

                    // Sections table (PE / ELF / WASM)
                    if !state.sections.is_empty() {
                        ui.add_space(18.0);
                        ui.label(
                            RichText::new(format!("SECTIONS ({})", state.sections.len()))
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(6.0);
                        egui::Grid::new(("bin_sec_grid", &state.path))
                            .num_columns(6)
                            .spacing([16.0, 5.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for h in ["NAME", "FLAGS", "VADDR", "VSIZE", "RAW SIZE", "ENTROPY"] {
                                    ui.label(RichText::new(h).monospace().size(10.5).strong().color(p.text_secondary));
                                }
                                ui.end_row();
                                for sec in &state.sections {
                                    ui.label(RichText::new(&sec.name).monospace().size(11.0).color(p.text_primary));
                                    ui.label(RichText::new(&sec.flags).monospace().size(11.0).color(p.accent));
                                    ui.label(RichText::new(format!("0x{:08X}", sec.virtual_addr)).monospace().size(11.0).color(p.text_secondary));
                                    ui.label(RichText::new(format_size(sec.virtual_size)).monospace().size(11.0).color(p.text_primary));
                                    ui.label(RichText::new(format_size(sec.raw_size)).monospace().size(11.0).color(p.text_primary));
                                    let ent_col = if sec.entropy > 7.2 {
                                        Color32::from_rgb(255, 110, 90)
                                    } else {
                                        p.text_primary
                                    };
                                    ui.label(RichText::new(format!("{:.2}", sec.entropy)).monospace().size(11.0).color(ent_col));
                                    ui.end_row();
                                }
                            });
                    }

                    // Imported DLLs / WASM Exports
                    if !state.symbols_or_imports.is_empty() {
                        ui.add_space(18.0);
                        ui.label(
                            RichText::new(format!("IMPORTS / EXPORTS ({})", state.symbols_or_imports.len()))
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for sym in &state.symbols_or_imports {
                                egui::Frame::NONE
                                    .fill(p.bg_surface_alt)
                                    .stroke(Stroke::new(1.0, p.border_subtle))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(sym).monospace().size(10.5).color(p.text_primary));
                                    });
                            }
                        });
                    }

                    // Package / Archive Entries (ZIP, JAR, APK, WHL, NUPKG, AR, DEB)
                    if !state.package_entries.is_empty() {
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("PACKAGE CONTENTS ({})", state.package_entries.len()))
                                    .monospace()
                                    .size(11.0)
                                    .strong()
                                    .color(p.accent),
                            );
                            ui.add_space(10.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut state.package_search)
                                    .hint_text("Filter package files...")
                                    .desired_width(240.0)
                                    .font(FontId::monospace(11.0)),
                            );
                        });
                        ui.add_space(6.0);

                        let q = state.package_search.trim().to_ascii_lowercase();
                        let mut clicked_idx = None;
                        let filtered: Vec<usize> = state
                            .package_entries
                            .iter()
                            .enumerate()
                            .filter(|(_, e)| q.is_empty() || e.name.to_ascii_lowercase().contains(&q))
                            .map(|(i, _)| i)
                            .collect();

                        egui::Frame::NONE
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0, p.border_subtle))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ScrollArea::vertical()
                                    .id_salt(("pkg_list", &state.path))
                                    .max_height(260.0)
                                    .show_rows(ui, 22.0, filtered.len(), |ui, range| {
                                        for row_i in range {
                                            let idx = filtered[row_i];
                                            let entry = &state.package_entries[idx];
                                            let is_sel = state.selected_package_entry == Some(idx);
                                            let row_resp = ui.horizontal(|ui| {
                                                let lbl = ui
                                                    .add(
                                                        egui::Label::new(
                                                            RichText::new(&entry.name)
                                                                .monospace()
                                                                .size(11.0)
                                                                .color(if is_sel { p.accent } else { p.text_primary }),
                                                        )
                                                        .selectable(false)
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_cursor(CursorIcon::PointingHand);
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.label(
                                                        RichText::new(format_size(entry.uncompressed_size))
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(p.text_secondary),
                                                    );
                                                });
                                                lbl.clicked()
                                            });
                                            if row_resp.inner {
                                                clicked_idx = Some(idx);
                                            }
                                        }
                                    });
                            });
                        if let Some(idx) = clicked_idx {
                            state.preview_zip_entry(idx);
                        }

                        if let Some(ref preview) = state.selected_package_preview {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("SELECTED ENTRY PREVIEW")
                                    .monospace()
                                    .size(10.5)
                                    .strong()
                                    .color(p.accent),
                            );
                            ui.add_space(4.0);
                            egui::Frame::NONE
                                .fill(p.bg_surface_alt)
                                .stroke(Stroke::new(1.0, p.border_subtle))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ScrollArea::vertical()
                                        .id_salt(("pkg_prev", &state.path))
                                        .max_height(240.0)
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(preview)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(p.text_primary),
                                            );
                                        });
                                });
                        }
                    }
                });
        });
}

fn render_hex_tab(ui: &mut Ui, state: &mut BinaryViewerState, p: &Palette) {
    // Hex search & jump bar
    egui::Frame::NONE
        .fill(p.bg_surface_alt)
        .inner_margin(Margin::symmetric(14, 6))
        .stroke(Stroke::new(1.0, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("OFFSET:").monospace().size(10.5).color(p.text_secondary));
                let jump_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.hex_jump_input)
                        .hint_text("0x0000")
                        .desired_width(96.0)
                        .font(FontId::monospace(11.0)),
                );
                if jump_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let s = state.hex_jump_input.trim().trim_start_matches("0x").trim_start_matches("0X");
                    if let Ok(off) = usize::from_str_radix(s, 16) {
                        state.hex_scroll_to_row = Some(off / 16);
                    }
                }
                ui.add_space(12.0);
                ui.label(RichText::new("FIND HEX / ASCII:").monospace().size(10.5).color(p.text_secondary));
                let find_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.hex_search_input)
                        .hint_text("e.g. MZ or 50 4B 03 04")
                        .desired_width(180.0)
                        .font(FontId::monospace(11.0)),
                );
                if find_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    state.run_hex_search();
                }
                if ui.button(RichText::new("SEARCH").monospace().size(10.5)).clicked() {
                    state.run_hex_search();
                }
                if !state.hex_match_offsets.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "{} / {}",
                            state.hex_active_match + 1,
                            state.hex_match_offsets.len()
                        ))
                        .monospace()
                        .size(10.5)
                        .color(p.accent),
                    );
                    if ui.button(RichText::new("NEXT").monospace().size(10.0)).clicked() {
                        state.hex_active_match = (state.hex_active_match + 1) % state.hex_match_offsets.len();
                        state.hex_scroll_to_row = Some(state.hex_match_offsets[state.hex_active_match] / 16);
                    }
                }
            });
        });

    let total_rows = (state.raw_bytes.len() + 15) / 16;
    let row_h = 18.0;
    let mut scroll = ScrollArea::vertical()
        .id_salt(("bin_hex_scroll", &state.path))
        .auto_shrink([false, false]);
    if let Some(target_row) = state.hex_scroll_to_row.take() {
        scroll = scroll.vertical_scroll_offset(target_row as f32 * row_h);
    }

    scroll.show_rows(ui, row_h, total_rows, |ui, range| {
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(16, 6))
            .show(ui, |ui| {
                for row in range {
                    let start = row * 16;
                    let end = (start + 16).min(state.raw_bytes.len());
                    let chunk = &state.raw_bytes[start..end];
                    let mut hex_str = String::with_capacity(50);
                    let mut asc_str = String::with_capacity(16);
                    for i in 0..16 {
                        if i == 8 {
                            hex_str.push(' ');
                        }
                        if i < chunk.len() {
                            let b = chunk[i];
                            hex_str.push_str(&format!("{:02X} ", b));
                            asc_str.push(if (0x20..=0x7E).contains(&b) { b as char } else { '.' });
                        } else {
                            hex_str.push_str("   ");
                            asc_str.push(' ');
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{:08X}", start))
                                .monospace()
                                .size(11.5)
                                .color(p.accent),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(hex_str)
                                .monospace()
                                .size(11.5)
                                .color(p.text_primary),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(asc_str)
                                .monospace()
                                .size(11.5)
                                .color(p.text_secondary),
                        );
                    });
                }
            });
    });
}

fn render_strings_tab(ui: &mut Ui, state: &mut BinaryViewerState, p: &Palette) {
    egui::Frame::NONE
        .fill(p.bg_surface_alt)
        .inner_margin(Margin::symmetric(14, 6))
        .stroke(Stroke::new(1.0, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("FILTER:").monospace().size(10.5).color(p.text_secondary));
                ui.add(
                    egui::TextEdit::singleline(&mut state.strings_search)
                        .hint_text("Search strings...")
                        .desired_width(220.0)
                        .font(FontId::monospace(11.0)),
                );
                ui.add_space(10.0);
                ui.label(RichText::new("MIN LEN:").monospace().size(10.5).color(p.text_secondary));
                for ml in [4usize, 6, 8, 12] {
                    let act = state.strings_min_len == ml;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{}", ml))
                                    .monospace()
                                    .size(10.5)
                                    .color(if act { p.on_accent } else { p.text_primary }),
                            )
                            .fill(if act { p.accent } else { p.bg_surface })
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        state.strings_min_len = ml;
                        state.re_extract_strings();
                    }
                }
            });
        });

    let q = state.strings_search.trim().to_ascii_lowercase();
    let indices: Vec<usize> = state
        .extracted_strings
        .iter()
        .enumerate()
        .filter(|(_, s)| q.is_empty() || s.text.to_ascii_lowercase().contains(&q))
        .map(|(i, _)| i)
        .collect();

    ScrollArea::vertical()
        .id_salt(("bin_str_scroll", &state.path))
        .auto_shrink([false, false])
        .show_rows(ui, 19.0, indices.len(), |ui, range| {
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(16, 4))
                .show(ui, |ui| {
                    for row in range {
                        let item = &state.extracted_strings[indices[row]];
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("0x{:08X}", item.offset))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.accent),
                            );
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(&item.text)
                                    .monospace()
                                    .size(11.5)
                                    .color(p.text_primary),
                            );
                        });
                    }
                });
        });
}

use crate::detector::SystemKind;
use crate::theme::{pill_button, pill_search_bar, Palette};
use eframe::egui::{
    self, CornerRadius, Margin, RichText, ScrollArea, Stroke, Ui,
};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemTab {
    Overview,
    Entries,
    Strings,
    Hex,
}

#[derive(Debug, Clone)]
pub struct SystemEntryRow {
    pub col1: String,
    pub col2: String,
    pub col3: String,
}

pub struct SystemViewerState {
    pub path: PathBuf,
    pub kind: SystemKind,
    pub format_name: String,
    pub total_size: u64,
    pub tab: SystemTab,
    pub summary_kv: Vec<(String, String)>,
    pub entries_title: String,
    pub entries_headers: [String; 3],
    pub entries: Vec<SystemEntryRow>,
    pub strings: Vec<String>,
    pub hex_sample: Vec<u8>,
    pub search_query: String,
}

impl SystemViewerState {
    pub fn load(path: &Path, kind: SystemKind, format_name: String) -> Self {
        let total_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let bytes = read_bounded(path, 2 * 1024 * 1024);
        let hex_sample = bytes[..bytes.len().min(32 * 1024)].to_vec();

        let mut summary_kv = vec![
            ("FORMAT".into(), format_name.clone()),
            ("FILE SIZE".into(), format_size(total_size)),
        ];
        let mut entries_title = "DETECTED ITEMS".to_string();
        let mut entries_headers = ["NAME / KEY".into(), "TYPE / DETAILS".into(), "SIZE / OFFSET".into()];
        let mut entries: Vec<SystemEntryRow> = Vec::new();

        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        // Dispatch specialized parsers by magic bytes & extension
        if ext == "lnk" || (bytes.len() >= 20 && bytes[0..4] == [0x4C, 0x00, 0x00, 0x00]) {
            parse_lnk(&bytes, &mut summary_kv);
        } else if ext == "mo" || is_gettext_mo(&bytes) {
            entries_title = "GETTEXT TRANSLATION CATALOG".into();
            entries_headers = ["SOURCE (MSGID)".into(), "TRANSLATION (MSGSTR)".into(), "INDEX".into()];
            parse_gettext_mo(&bytes, &mut summary_kv, &mut entries);
        } else if bytes.starts_with(b"MSCF") {
            entries_title = "CABINET ARCHIVE FILES".into();
            entries_headers = ["FILENAME".into(), "FOLDER".into(), "UNCOMPRESSED SIZE".into()];
            parse_cab(&bytes, &mut summary_kv, &mut entries);
        } else if bytes.starts_with(b"regf") {
            parse_regf_hive(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"ElfFile\0") {
            parse_evtx(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"MDMP") {
            parse_minidump(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"QFI\xfb") {
            parse_qcow2(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"vhdxfile") {
            summary_kv.push(("DISK CONTAINER".into(), "Hyper-V Virtual Hard Disk v2 (VHDX)".into()));
        } else if bytes.starts_with(b"MSWIM\0\0\0") || bytes.starts_with(b"WLPWM\0\0\0") {
            parse_wim(&bytes, &mut summary_kv);
        } else if bytes.len() >= 0x40 && bytes[0x40..].starts_with(&[0x7F, 0x10, 0xDA, 0xBE]) {
            parse_vdi(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"b0VIM") {
            parse_vim_swap(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"LPKSHHRH") {
            parse_systemd_journal(&bytes, &mut summary_kv);
        } else if bytes.len() > 0x8006 && &bytes[0x8001..0x8006] == b"CD001" {
            entries_title = "ISO 9660 VOLUME INFO".into();
            parse_iso9660(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"MZ") {
            parse_pe_brief(&bytes, &mut summary_kv);
        } else if bytes.starts_with(b"\x7FELF") {
            parse_elf_brief(&bytes, &mut summary_kv);
        } else if matches!(ext.as_str(), "mbr" | "gpt" | "img" | "raw" | "vhd")
            || (bytes.len() >= 512 && bytes[510] == 0x55 && bytes[511] == 0xAA)
        {
            entries_title = "PARTITION TABLE (MBR / GPT)".into();
            entries_headers = ["PARTITION".into(), "TYPE / GUID".into(), "LBA RANGE / SIZE".into()];
            parse_mbr_gpt(&bytes, &mut summary_kv, &mut entries);
        }

        // Extract printable ASCII strings (min length 5) for quick forensic inspection
        let strings = extract_ascii_strings(&bytes[..bytes.len().min(512 * 1024)], 5, 1500);
        summary_kv.push(("EXTRACTED STRINGS".into(), strings.len().to_string()));

        let default_tab = if !entries.is_empty() {
            SystemTab::Entries
        } else {
            SystemTab::Overview
        };

        Self {
            path: path.to_path_buf(),
            kind,
            format_name,
            total_size,
            tab: default_tab,
            summary_kv,
            entries_title,
            entries_headers,
            entries,
            strings,
            hex_sample,
            search_query: String::new(),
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

fn parse_lnk(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 76 {
        return;
    }
    let flags = u32::from_le_bytes([b[20], b[21], b[22], b[23]]);
    let attrs = u32::from_le_bytes([b[24], b[25], b[26], b[27]]);
    let target_size = u32::from_le_bytes([b[52], b[53], b[54], b[55]]);
    let show_cmd = u32::from_le_bytes([b[60], b[61], b[62], b[63]]);
    kv.push(("SHELL LINK FLAGS".into(), format!("0x{:08X}", flags)));
    kv.push(("FILE ATTRIBUTES".into(), format!("0x{:08X}", attrs)));
    kv.push(("TARGET FILE SIZE".into(), format_size(target_size as u64)));
    let show_s = match show_cmd {
        3 => "Maximized",
        7 => "Minimized",
        _ => "Normal",
    };
    kv.push(("WINDOW MODE".into(), show_s.into()));
    let mut flag_names = Vec::new();
    if flags & 0x01 != 0 { flag_names.push("IDList"); }
    if flags & 0x02 != 0 { flag_names.push("LinkInfo"); }
    if flags & 0x04 != 0 { flag_names.push("Name"); }
    if flags & 0x08 != 0 { flag_names.push("RelativePath"); }
    if flags & 0x10 != 0 { flag_names.push("WorkingDir"); }
    if flags & 0x20 != 0 { flag_names.push("Arguments"); }
    if flags & 0x40 != 0 { flag_names.push("IconLocation"); }
    if !flag_names.is_empty() {
        kv.push(("PRESENT SECTIONS".into(), flag_names.join(", ")));
    }
}

fn is_gettext_mo(b: &[u8]) -> bool {
    b.len() >= 28
        && (b[0..4] == [0xDE, 0x12, 0x04, 0x95] || b[0..4] == [0x95, 0x04, 0x12, 0xDE])
}

fn parse_gettext_mo(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<SystemEntryRow>) {
    if b.len() < 28 {
        return;
    }
    let le = b[0..4] == [0xDE, 0x12, 0x04, 0x95];
    let rd = |off: usize| -> u32 {
        let sl: [u8; 4] = b[off..off + 4].try_into().unwrap_or([0; 4]);
        if le { u32::from_le_bytes(sl) } else { u32::from_be_bytes(sl) }
    };
    let rev = rd(4);
    let count = rd(8) as usize;
    let orig_off = rd(12) as usize;
    let trans_off = rd(16) as usize;
    kv.push(("ENDIANNESS".into(), if le { "Little-Endian" } else { "Big-Endian" }.into()));
    kv.push(("REVISION".into(), format!("{}.{}", rev >> 16, rev & 0xFFFF)));
    kv.push(("TRANSLATION STRINGS".into(), count.to_string()));

    for i in 0..count.min(2000) {
        let oo = orig_off + i * 8;
        let to = trans_off + i * 8;
        if oo + 8 > b.len() || to + 8 > b.len() {
            break;
        }
        let olen = rd(oo) as usize;
        let opos = rd(oo + 4) as usize;
        let tlen = rd(to) as usize;
        let tpos = rd(to + 4) as usize;
        let orig = if opos.saturating_add(olen) <= b.len() {
            String::from_utf8_lossy(&b[opos..opos + olen]).replace('\n', " ↵ ")
        } else {
            String::new()
        };
        let trans = if tpos.saturating_add(tlen) <= b.len() {
            String::from_utf8_lossy(&b[tpos..tpos + tlen]).replace('\n', " ↵ ")
        } else {
            String::new()
        };
        rows.push(SystemEntryRow {
            col1: if orig.is_empty() { "<HEADER>".into() } else { orig },
            col2: trans,
            col3: format!("#{}", i),
        });
    }
}

fn parse_cab(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<SystemEntryRow>) {
    if b.len() < 36 {
        return;
    }
    let cb_cab = u32::from_le_bytes(b[8..12].try_into().unwrap_or([0; 4]));
    let coff_files = u32::from_le_bytes(b[16..20].try_into().unwrap_or([0; 4])) as usize;
    let ver_min = b[24];
    let ver_maj = b[25];
    let c_folders = u16::from_le_bytes([b[26], b[27]]);
    let c_files = u16::from_le_bytes([b[28], b[29]]) as usize;
    kv.push(("CABINET VERSION".into(), format!("{}.{}", ver_maj, ver_min)));
    kv.push(("DECLARED SIZE".into(), format_size(cb_cab as u64)));
    kv.push(("FOLDERS".into(), c_folders.to_string()));
    kv.push(("FILES".into(), c_files.to_string()));

    let mut pos = coff_files;
    for _ in 0..c_files.min(2000) {
        if pos + 16 >= b.len() {
            break;
        }
        let fsize = u32::from_le_bytes(b[pos..pos + 4].try_into().unwrap_or([0; 4]));
        let folder = u16::from_le_bytes([b[pos + 8], b[pos + 9]]);
        pos += 16;
        let nul = b[pos..].iter().position(|&c| c == 0).unwrap_or(0);
        let name = String::from_utf8_lossy(&b[pos..pos + nul]).into_owned();
        pos += nul + 1;
        rows.push(SystemEntryRow {
            col1: name,
            col2: format!("Folder #{}", folder),
            col3: format_size(fsize as u64),
        });
    }
}

fn parse_regf_hive(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 112 {
        return;
    }
    let major = u32::from_le_bytes(b[20..24].try_into().unwrap_or([0; 4]));
    let minor = u32::from_le_bytes(b[24..28].try_into().unwrap_or([0; 4]));
    let name_u16: Vec<u16> = b[48..112]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    let hive_name = String::from_utf16_lossy(&name_u16);
    kv.push(("REGISTRY HIVE".into(), format!("Windows Registry Hive v{}.{}", major, minor)));
    if !hive_name.is_empty() {
        kv.push(("HIVE NAME".into(), hive_name));
    }
}

fn parse_evtx(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 48 {
        return;
    }
    let first_chunk = u64::from_le_bytes(b[8..16].try_into().unwrap_or([0; 8]));
    let last_chunk = u64::from_le_bytes(b[16..24].try_into().unwrap_or([0; 8]));
    let next_rec = u64::from_le_bytes(b[24..32].try_into().unwrap_or([0; 8]));
    let chunk_cnt = u16::from_le_bytes([b[42], b[43]]);
    kv.push(("LOG ENGINE".into(), "Windows XML Event Log (EVTX)".into()));
    kv.push(("CHUNKS".into(), format!("{} (range {}..{})", chunk_cnt, first_chunk, last_chunk)));
    kv.push(("NEXT RECORD ID".into(), next_rec.to_string()));
}

fn parse_minidump(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 32 {
        return;
    }
    let streams = u32::from_le_bytes(b[8..12].try_into().unwrap_or([0; 4]));
    let ts = u32::from_le_bytes(b[20..24].try_into().unwrap_or([0; 4]));
    kv.push(("DUMP TYPE".into(), "Windows Minidump (MDMP)".into()));
    kv.push(("STREAM COUNT".into(), streams.to_string()));
    kv.push(("TIMESTAMP (UNIX)".into(), ts.to_string()));
}

fn parse_qcow2(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 32 {
        return;
    }
    let ver = u32::from_be_bytes(b[4..8].try_into().unwrap_or([0; 4]));
    let cluster_bits = u32::from_be_bytes(b[20..24].try_into().unwrap_or([0; 4]));
    let vsize = u64::from_be_bytes(b[24..32].try_into().unwrap_or([0; 8]));
    kv.push(("DISK FORMAT".into(), format!("QEMU Copy-On-Write v{}", ver)));
    kv.push(("VIRTUAL DISK SIZE".into(), format_size(vsize)));
    kv.push(("CLUSTER SIZE".into(), format!("{} bytes", 1u64 << cluster_bits.min(24))));
}

fn parse_wim(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 48 {
        return;
    }
    let flags = u32::from_le_bytes(b[16..20].try_into().unwrap_or([0; 4]));
    let img_cnt = u32::from_le_bytes(b[44..48].try_into().unwrap_or([0; 4]));
    kv.push(("IMAGE FORMAT".into(), "Windows Imaging Format (WIM / ESD)".into()));
    kv.push(("CONTAINED IMAGES".into(), img_cnt.to_string()));
    kv.push(("HEADER FLAGS".into(), format!("0x{:08X}", flags)));
}

fn parse_vdi(b: &[u8], kv: &mut Vec<(String, String)>) {
    let banner = String::from_utf8_lossy(&b[0..64]).trim_matches('\0').trim().to_string();
    kv.push(("VDI BANNER".into(), banner));
    if b.len() >= 0x180 {
        let disk_sz = u64::from_le_bytes(b[0x170..0x178].try_into().unwrap_or([0; 8]));
        kv.push(("VIRTUAL DISK SIZE".into(), format_size(disk_sz)));
    }
}

fn parse_vim_swap(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 300 {
        return;
    }
    let ver = String::from_utf8_lossy(&b[0..12]).trim_matches('\0').trim().to_string();
    let user = String::from_utf8_lossy(&b[28..68]).trim_matches('\0').trim().to_string();
    let host = String::from_utf8_lossy(&b[68..108]).trim_matches('\0').trim().to_string();
    let fname = String::from_utf8_lossy(&b[108..280]).trim_matches('\0').trim().to_string();
    kv.push(("VIM SWAP VERSION".into(), ver));
    if !user.is_empty() { kv.push(("USER".into(), user)); }
    if !host.is_empty() { kv.push(("HOSTNAME".into(), host)); }
    if !fname.is_empty() { kv.push(("ORIGINAL FILE".into(), fname)); }
}

fn parse_systemd_journal(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 168 {
        return;
    }
    let n_objects = u64::from_le_bytes(b[152..160].try_into().unwrap_or([0; 8]));
    let n_entries = u64::from_le_bytes(b[160..168].try_into().unwrap_or([0; 8]));
    kv.push(("LOG FORMAT".into(), "systemd Binary Journal (LPKSHHRH)".into()));
    kv.push(("TOTAL OBJECTS".into(), n_objects.to_string()));
    kv.push(("JOURNAL ENTRIES".into(), n_entries.to_string()));
}

fn parse_iso9660(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 0x8090 {
        return;
    }
    let pvd = &b[0x8000..];
    let sys_id = String::from_utf8_lossy(&pvd[8..40]).trim().to_string();
    let vol_id = String::from_utf8_lossy(&pvd[40..72]).trim().to_string();
    let vol_blocks = u32::from_le_bytes(pvd[80..84].try_into().unwrap_or([0; 4]));
    let blk_sz = u16::from_le_bytes([pvd[128], pvd[129]]) as u64;
    kv.push(("STANDARD".into(), "ISO 9660 Optical Disc Image (CD001)".into()));
    if !vol_id.is_empty() { kv.push(("VOLUME LABEL".into(), vol_id)); }
    if !sys_id.is_empty() { kv.push(("SYSTEM ID".into(), sys_id)); }
    kv.push(("LOGICAL BLOCK SIZE".into(), format!("{} bytes", blk_sz)));
    kv.push(("TOTAL VOLUME SIZE".into(), format_size(vol_blocks as u64 * blk_sz)));
}

fn parse_pe_brief(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 0x40 {
        return;
    }
    let pe_off = u32::from_le_bytes(b[0x3C..0x40].try_into().unwrap_or([0; 4])) as usize;
    if pe_off + 24 <= b.len() && &b[pe_off..pe_off + 4] == b"PE\0\0" {
        let machine = u16::from_le_bytes([b[pe_off + 4], b[pe_off + 5]]);
        let n_sec = u16::from_le_bytes([b[pe_off + 6], b[pe_off + 7]]);
        let arch = match machine {
            0x8664 => "x86-64 (AMD64)",
            0x014C => "x86 (i386)",
            0xAA64 => "ARM64 (AArch64)",
            _ => "Other",
        };
        kv.push(("BINARY FORMAT".into(), "PE / COFF System Module / Driver / EFI".into()));
        kv.push(("ARCHITECTURE".into(), format!("{} (0x{:04X})", arch, machine)));
        kv.push(("SECTIONS".into(), n_sec.to_string()));
    }
}

fn parse_elf_brief(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() < 24 {
        return;
    }
    let class = if b[4] == 2 { "64-bit" } else { "32-bit" };
    let etype = u16::from_le_bytes([b[16], b[17]]);
    let kind_s = match etype {
        1 => "Relocatable Object (.ko / .o)",
        2 => "Executable",
        3 => "Shared Object / PIE",
        4 => "Core Dump",
        _ => "ELF Binary",
    };
    kv.push(("BINARY FORMAT".into(), format!("ELF {} {}", class, kind_s)));
}

fn parse_mbr_gpt(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<SystemEntryRow>) {
    if b.len() >= 1024 && &b[512..520] == b"EFI PART" {
        let num_parts = u32::from_le_bytes(b[512 + 80..512 + 84].try_into().unwrap_or([0; 4]));
        let entry_sz = u32::from_le_bytes(b[512 + 84..512 + 88].try_into().unwrap_or([0; 4])) as usize;
        kv.push(("PARTITION SCHEME".into(), "GPT (GUID Partition Table)".into()));
        kv.push(("GPT ENTRIES".into(), num_parts.to_string()));
        if entry_sz >= 128 && b.len() >= 1024 + entry_sz {
            for i in 0..(num_parts as usize).min(32) {
                let off = 1024 + i * entry_sz;
                if off + 128 > b.len() {
                    break;
                }
                if b[off..off + 16].iter().all(|&x| x == 0) {
                    continue;
                }
                let first_lba = u64::from_le_bytes(b[off + 32..off + 40].try_into().unwrap_or([0; 8]));
                let last_lba = u64::from_le_bytes(b[off + 40..off + 48].try_into().unwrap_or([0; 8]));
                let name_u16: Vec<u16> = b[off + 56..off + 128]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&u| u != 0)
                    .collect();
                let name = String::from_utf16_lossy(&name_u16);
                let sz = (last_lba.saturating_sub(first_lba) + 1) * 512;
                rows.push(SystemEntryRow {
                    col1: if name.is_empty() { format!("GPT #{}", i + 1) } else { name },
                    col2: "GPT Partition".into(),
                    col3: format!("LBA {}..{} ({})", first_lba, last_lba, format_size(sz)),
                });
            }
        }
        return;
    }

    if b.len() >= 512 && b[510] == 0x55 && b[511] == 0xAA {
        kv.push(("PARTITION SCHEME".into(), "MBR (Master Boot Record, 0x55AA Verified)".into()));
        for i in 0..4 {
            let off = 446 + i * 16;
            let ptype = b[off + 4];
            if ptype == 0 {
                continue;
            }
            let lba = u32::from_le_bytes(b[off + 8..off + 12].try_into().unwrap_or([0; 4]));
            let secs = u32::from_le_bytes(b[off + 12..off + 16].try_into().unwrap_or([0; 4]));
            let pname = match ptype {
                0x07 => "NTFS / exFAT",
                0x0B | 0x0C => "FAT32",
                0x82 => "Linux Swap",
                0x83 => "Linux Filesystem",
                0xEE => "GPT Protective MBR",
                0xEF => "EFI System Partition",
                _ => "Partition",
            };
            rows.push(SystemEntryRow {
                col1: format!("MBR #{}", i + 1),
                col2: format!("{} (0x{:02X})", pname, ptype),
                col3: format!("LBA {} · {}", lba, format_size(secs as u64 * 512)),
            });
        }
    }
}

fn extract_ascii_strings(b: &[u8], min_len: usize, cap: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for &byte in b {
        if (0x20..=0x7E).contains(&byte) {
            cur.push(byte as char);
        } else {
            if cur.len() >= min_len {
                out.push(std::mem::take(&mut cur));
                if out.len() >= cap {
                    break;
                }
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() >= min_len && out.len() < cap {
        out.push(cur);
    }
    out
}

pub fn render_system_viewer(ui: &mut Ui, state: &mut SystemViewerState, p: &Palette) {
    // Top toolbar
    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(14, 8))
        .stroke(Stroke::new(1.0, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if pill_button(ui, "OVERVIEW", state.tab == SystemTab::Overview, p).clicked() {
                    state.tab = SystemTab::Overview;
                }
                if !state.entries.is_empty()
                    && pill_button(
                        ui,
                        &format!("ENTRIES ({})", state.entries.len()),
                        state.tab == SystemTab::Entries,
                        p,
                    )
                    .clicked()
                {
                    state.tab = SystemTab::Entries;
                }
                if pill_button(
                    ui,
                    &format!("STRINGS ({})", state.strings.len()),
                    state.tab == SystemTab::Strings,
                    p,
                )
                .clicked()
                {
                    state.tab = SystemTab::Strings;
                }
                if pill_button(ui, "HEX", state.tab == SystemTab::Hex, p).clicked() {
                    state.tab = SystemTab::Hex;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    pill_search_bar(
                        ui,
                        &mut state.search_query,
                        "Filter entries / strings...",
                        230.0,
                        false,
                        p,
                    );
                });
            });
        });

    let q = state.search_query.trim().to_ascii_lowercase();

    ScrollArea::vertical()
        .id_salt(("ufo_sys_scroll", &state.path, state.tab as u8))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(20, 14))
                .show(ui, |ui| match state.tab {
                    SystemTab::Overview => {
                        ui.label(
                            RichText::new("SYSTEM / DISK / FIRMWARE SUMMARY")
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(8.0);
                        egui::Grid::new(("sys_kv_grid", &state.path))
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
                    }
                    SystemTab::Entries => {
                        ui.label(
                            RichText::new(&state.entries_title)
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(8.0);
                        egui::Grid::new(("sys_entries_grid", &state.path))
                            .num_columns(3)
                            .spacing([18.0, 5.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for h in &state.entries_headers {
                                    ui.label(RichText::new(h).monospace().size(10.5).strong().color(p.text_secondary));
                                }
                                ui.end_row();
                                for row in state.entries.iter().filter(|r| {
                                    q.is_empty()
                                        || r.col1.to_ascii_lowercase().contains(&q)
                                        || r.col2.to_ascii_lowercase().contains(&q)
                                }) {
                                    ui.label(RichText::new(&row.col1).monospace().size(11.0).color(p.text_primary));
                                    ui.label(RichText::new(&row.col2).monospace().size(11.0).color(p.accent));
                                    ui.label(RichText::new(&row.col3).monospace().size(11.0).color(p.text_muted));
                                    ui.end_row();
                                }
                            });
                    }
                    SystemTab::Strings => {
                        for s in state
                            .strings
                            .iter()
                            .filter(|s| q.is_empty() || s.to_ascii_lowercase().contains(&q))
                            .take(1000)
                        {
                            ui.label(RichText::new(s).monospace().size(11.0).color(p.text_primary));
                        }
                    }
                    SystemTab::Hex => {
                        let bytes = &state.hex_sample;
                        let rows = (bytes.len() + 15) / 16;
                        for r in 0..rows.min(1024) {
                            let off = r * 16;
                            let end = (off + 16).min(bytes.len());
                            let mut hex_part = String::with_capacity(48);
                            let mut asc_part = String::with_capacity(16);
                            for i in off..off + 16 {
                                if i < end {
                                    hex_part.push_str(&format!("{:02X} ", bytes[i]));
                                    let c = bytes[i];
                                    asc_part.push(if (0x20..=0x7E).contains(&c) { c as char } else { '.' });
                                } else {
                                    hex_part.push_str("   ");
                                    asc_part.push(' ');
                                }
                            }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{:08X}", off)).monospace().size(11.0).color(p.accent));
                                ui.label(RichText::new(hex_part).monospace().size(11.0).color(p.text_primary));
                                ui.label(RichText::new(asc_part).monospace().size(11.0).color(p.text_secondary));
                            });
                        }
                    }
                });
        });
}

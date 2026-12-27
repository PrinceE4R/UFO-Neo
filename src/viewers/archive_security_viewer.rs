use crate::detector::ArchiveSecurityKind;
use crate::theme::{pill_button, pill_search_bar, Palette};
use eframe::egui::{
    self, CornerRadius, CursorIcon, Margin, RichText, ScrollArea, Stroke, Ui,
};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchSecTab {
    Items,
    Overview,
    Preview,
    Hex,
}

#[derive(Debug, Clone)]
pub struct ArchSecRow {
    pub col1: String,
    pub col2: String,
    pub col3: String,
    pub col4: String,
}

pub struct ArchiveSecurityState {
    pub path: PathBuf,
    pub kind: ArchiveSecurityKind,
    pub format_name: String,
    pub total_size: u64,
    pub tab: ArchSecTab,
    pub summary_kv: Vec<(String, String)>,
    pub items_title: String,
    pub items_headers: [String; 4],
    pub items: Vec<ArchSecRow>,
    pub preview_title: String,
    pub preview_text: String,
    pub hex_sample: Vec<u8>,
    pub search_query: String,
    pub is_zip_archive: bool,
}

impl ArchiveSecurityState {
    pub fn load(path: &Path, kind: ArchiveSecurityKind, format_name: String) -> Self {
        let total_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let max_read = match kind {
            ArchiveSecurityKind::Archive | ArchiveSecurityKind::MobilePkg => 64 * 1024 * 1024,
            _ => 8 * 1024 * 1024,
        };
        let bytes = read_bounded(path, max_read);
        let hex_sample = bytes[..bytes.len().min(32 * 1024)].to_vec();

        let mut summary_kv = vec![
            ("FORMAT".into(), format_name.clone()),
            ("FILE SIZE".into(), format_size(total_size)),
        ];
        let mut items_title = "ENTRIES".to_string();
        let mut items_headers = [
            "PATH / NAME".into(),
            "TYPE / PROTO".into(),
            "SIZE / DETAIL".into(),
            "EXTRA".into(),
        ];
        let mut items: Vec<ArchSecRow> = Vec::new();
        let mut preview_title = String::new();
        let mut preview_text = String::new();
        let mut is_zip_archive = false;

        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let fname_low = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        match kind {
            ArchiveSecurityKind::Archive | ArchiveSecurityKind::MobilePkg => {
                if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) || bytes.starts_with(&[0x50, 0x4B, 0x05, 0x06]) {
                    is_zip_archive = true;
                    items_title = "ARCHIVE CONTENTS (CLICK ANY TEXT FILE TO PREVIEW)".into();
                    items_headers = ["PATH".into(), "METHOD".into(), "UNCOMPRESSED".into(), "COMPRESSED".into()];
                    parse_zip_entries(&bytes, &mut summary_kv, &mut items);
                } else if ext == "tar" || (bytes.len() > 265 && &bytes[257..262] == b"ustar") {
                    items_title = "TAR ARCHIVE CONTENTS".into();
                    items_headers = ["PATH".into(), "TYPE".into(), "SIZE".into(), "MODE".into()];
                    parse_tar_entries(&bytes, &mut summary_kv, &mut items);
                } else if bytes.starts_with(&[0x1F, 0x8B]) {
                    summary_kv.push(("COMPRESSION".into(), "GZIP (RFC 1952)".into()));
                    if fname_low.ends_with(".tar.gz") || ext == "tgz" || ext == "unitypackage" {
                        let mut dec = GzDecoder::new(Cursor::new(&bytes));
                        let mut out = Vec::new();
                        let _ = dec.take(32 * 1024 * 1024).read_to_end(&mut out);
                        if out.len() >= 512 {
                            items_title = "TAR.GZ / UNITYPACKAGE CONTENTS".into();
                            items_headers = ["PATH".into(), "TYPE".into(), "SIZE".into(), "MODE".into()];
                            parse_tar_entries(&out, &mut summary_kv, &mut items);
                        }
                    } else {
                        let mut dec = GzDecoder::new(Cursor::new(&bytes));
                        let mut out = Vec::new();
                        let _ = dec.take(512 * 1024).read_to_end(&mut out);
                        summary_kv.push(("DECOMPRESSED SAMPLE".into(), format_size(out.len() as u64)));
                        if !out.is_empty() && !out.iter().take(2048).any(|&b| b == 0) {
                            preview_title = "DECOMPRESSED GZIP TEXT".into();
                            preview_text = String::from_utf8_lossy(&out).into_owned();
                        }
                    }
                } else if bytes.starts_with(b"IWAD") || bytes.starts_with(b"PWAD") {
                    items_title = "WAD LUMP DIRECTORY".into();
                    items_headers = ["LUMP NAME".into(), "INDEX".into(), "SIZE".into(), "OFFSET".into()];
                    parse_wad(&bytes, &mut summary_kv, &mut items);
                } else if bytes.starts_with(b"PACK") && bytes.len() >= 12 {
                    items_title = "PAK ARCHIVE DIRECTORY".into();
                    items_headers = ["PATH".into(), "INDEX".into(), "SIZE".into(), "OFFSET".into()];
                    parse_quake_pak(&bytes, &mut summary_kv, &mut items);
                } else if bytes.starts_with(&[0x34, 0x12, 0xAA, 0x55]) {
                    parse_vpk(&bytes, &mut summary_kv);
                } else if bytes.starts_with(b"7z\xBC\xAF\x27\x1C") {
                    summary_kv.push(("CONTAINER".into(), "7-Zip Archive (LZMA/LZMA2)".into()));
                    if bytes.len() >= 8 {
                        summary_kv.push(("VERSION".into(), format!("{}.{}", bytes[6], bytes[7])));
                    }
                } else if bytes.starts_with(b"Rar!") {
                    let ver = if bytes.len() >= 8 && bytes[6] == 0x01 { "RAR5" } else { "RAR4" };
                    summary_kv.push(("CONTAINER".into(), format!("WinRAR Archive ({})", ver)));
                } else if bytes.starts_with(b"BZh") {
                    summary_kv.push(("COMPRESSION".into(), "Bzip2 Stream (BZh)".into()));
                } else if bytes.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
                    summary_kv.push(("COMPRESSION".into(), "XZ / LZMA2 Stream".into()));
                } else if bytes.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
                    summary_kv.push(("COMPRESSION".into(), "Zstandard (ZSTD) Frame".into()));
                } else if bytes.starts_with(&[0x04, 0x22, 0x4D, 0x18]) {
                    summary_kv.push(("COMPRESSION".into(), "LZ4 Frame".into()));
                } else if bytes.starts_with(b"!<arch>\n") {
                    items_title = "UNIX AR ARCHIVE MEMBERS".into();
                    items_headers = ["MEMBER".into(), "INDEX".into(), "SIZE".into(), "OFFSET".into()];
                    parse_unix_ar(&bytes, &mut summary_kv, &mut items);
                } else if bytes.starts_with(b"dex\n") || bytes.starts_with(b"dey\n") {
                    items_title = "DEX CLASS / STRING DESCRIPTORS".into();
                    items_headers = ["DESCRIPTOR".into(), "KIND".into(), "INDEX".into(), "DETAIL".into()];
                    parse_android_dex(&bytes, &mut summary_kv, &mut items);
                } else if bytes.starts_with(b"vdex") {
                    summary_kv.push(("ANDROID ART".into(), "Android Verified DEX (VDEX)".into()));
                } else if bytes.starts_with(b"BOMStore") {
                    summary_kv.push(("APPLE CAR".into(), "Apple Compiled Asset Catalog (BOMStore)".into()));
                } else if bytes.starts_with(b"bplist00") {
                    summary_kv.push(("APPLE PLIST".into(), "Binary Property List (bplist00)".into()));
                }
            }
            ArchiveSecurityKind::PacketCapture => {
                items_title = "CAPTURED NETWORK PACKETS".into();
                items_headers = ["NO / TIME".into(), "PROTOCOL".into(), "SOURCE → DESTINATION".into(), "LENGTH".into()];
                parse_pcap(&bytes, &mut summary_kv, &mut items);
            }
            ArchiveSecurityKind::Torrent => {
                items_title = "TORRENT FILES".into();
                items_headers = ["PATH".into(), "INDEX".into(), "SIZE".into(), "DETAIL".into()];
                parse_torrent(&bytes, &mut summary_kv, &mut items);
            }
            ArchiveSecurityKind::CertificateKey => {
                parse_cert_or_key(&bytes, &mut summary_kv, &mut preview_title, &mut preview_text);
            }
            ArchiveSecurityKind::VaultEncrypted => {
                if bytes.len() >= 12 && bytes[0..8] == [0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5] {
                    let minor = u16::from_le_bytes([bytes[8], bytes[9]]);
                    let major = u16::from_le_bytes([bytes[10], bytes[11]]);
                    summary_kv.push(("DATABASE".into(), format!("KeePass Password Database (KDBX {}.{})", major, minor)));
                }
                let mut h = Sha256::new();
                h.update(&bytes);
                let digest: String = h.finalize().iter().take(16).map(|b| format!("{:02X}", b)).collect();
                summary_kv.push(("SHA-256 (PREFIX)".into(), format!("{}...", digest)));
                summary_kv.push(("SHANNON ENTROPY".into(), format!("{:.3} bits/byte", shannon_entropy(&bytes))));
            }
        }

        let default_tab = if !items.is_empty() {
            ArchSecTab::Items
        } else if !preview_text.is_empty() {
            ArchSecTab::Preview
        } else {
            ArchSecTab::Overview
        };

        Self {
            path: path.to_path_buf(),
            kind,
            format_name,
            total_size,
            tab: default_tab,
            summary_kv,
            items_title,
            items_headers,
            items,
            preview_title,
            preview_text,
            hex_sample,
            search_query: String::new(),
            is_zip_archive,
        }
    }

    pub fn preview_zip_member(&mut self, member_name: &str) {
        let Ok(file) = std::fs::File::open(&self.path) else {
            return;
        };
        let Ok(mut zip) = zip::ZipArchive::new(file) else {
            return;
        };
        if let Ok(entry) = zip.by_name(member_name) {
            let mut buf = Vec::new();
            let _ = entry.take(256 * 1024).read_to_end(&mut buf);
            self.preview_title = format!("ZIP MEMBER: {}", member_name);
            if buf.iter().take(2048).any(|&b| b == 0) {
                self.preview_text = format!(
                    "[Binary file inside archive — {} bytes]\nFirst 64 bytes:\n{}",
                    buf.len(),
                    buf.iter().take(64).map(|b| format!("{:02X}", b)).collect::<Vec<_>>().join(" ")
                );
            } else {
                self.preview_text = String::from_utf8_lossy(&buf).into_owned();
            }
            self.tab = ArchSecTab::Preview;
        };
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

fn shannon_entropy(b: &[u8]) -> f64 {
    if b.is_empty() {
        return 0.0;
    }
    let mut freq = [0u64; 256];
    for &x in b {
        freq[x as usize] += 1;
    }
    let n = b.len() as f64;
    let mut ent = 0.0;
    for &c in &freq {
        if c > 0 {
            let p = c as f64 / n;
            ent -= p * p.log2();
        }
    }
    ent
}

fn parse_zip_entries(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(b)) else {
        return;
    };
    let total = zip.len();
    let mut total_uncomp = 0u64;
    for i in 0..total.min(4000) {
        if let Ok(f) = zip.by_index(i) {
            total_uncomp = total_uncomp.saturating_add(f.size());
            rows.push(ArchSecRow {
                col1: f.name().to_string(),
                col2: format!("{:?}", f.compression()),
                col3: format_size(f.size()),
                col4: format_size(f.compressed_size()),
            });
        }
    }
    kv.push(("ARCHIVE ENTRIES".into(), total.to_string()));
    kv.push(("TOTAL UNCOMPRESSED".into(), format_size(total_uncomp)));
}

fn parse_tar_entries(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    let mut pos = 0usize;
    while pos + 512 <= b.len() && rows.len() < 3000 {
        let hdr = &b[pos..pos + 512];
        if hdr.iter().all(|&x| x == 0) {
            break;
        }
        let name = String::from_utf8_lossy(&hdr[0..100]).trim_matches('\0').trim().to_string();
        if name.is_empty() {
            break;
        }
        let mode = String::from_utf8_lossy(&hdr[100..108]).trim_matches('\0').trim().to_string();
        let sz_s = String::from_utf8_lossy(&hdr[124..136]).trim_matches('\0').trim().to_string();
        let size = u64::from_str_radix(&sz_s, 8).unwrap_or(0);
        let tflag = hdr[156] as char;
        let kind = match tflag {
            '5' => "DIR",
            '2' => "SYMLINK",
            _ => "FILE",
        };
        rows.push(ArchSecRow {
            col1: name,
            col2: kind.into(),
            col3: format_size(size),
            col4: mode,
        });
        let blocks = (size as usize + 511) / 512;
        pos = pos.saturating_add(512 + blocks * 512);
    }
    kv.push(("TAR ENTRIES".into(), rows.len().to_string()));
}

fn parse_wad(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    if b.len() < 12 {
        return;
    }
    let kind = String::from_utf8_lossy(&b[0..4]).to_string();
    let n_lumps = u32::from_le_bytes(b[4..8].try_into().unwrap_or([0; 4])) as usize;
    let dir_off = u32::from_le_bytes(b[8..12].try_into().unwrap_or([0; 4])) as usize;
    kv.push(("WAD TYPE".into(), kind));
    kv.push(("LUMP COUNT".into(), n_lumps.to_string()));
    for i in 0..n_lumps.min(2000) {
        let off = dir_off + i * 16;
        if off + 16 > b.len() {
            break;
        }
        let fpos = u32::from_le_bytes(b[off..off + 4].try_into().unwrap_or([0; 4]));
        let fsz = u32::from_le_bytes(b[off + 4..off + 8].try_into().unwrap_or([0; 4]));
        let name = String::from_utf8_lossy(&b[off + 8..off + 16]).trim_matches('\0').to_string();
        rows.push(ArchSecRow {
            col1: name,
            col2: format!("#{}", i),
            col3: format_size(fsz as u64),
            col4: format!("0x{:08X}", fpos),
        });
    }
}

fn parse_quake_pak(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    let dir_off = u32::from_le_bytes(b[4..8].try_into().unwrap_or([0; 4])) as usize;
    let dir_len = u32::from_le_bytes(b[8..12].try_into().unwrap_or([0; 4])) as usize;
    let count = dir_len / 64;
    kv.push(("PAK ENTRIES".into(), count.to_string()));
    for i in 0..count.min(2000) {
        let off = dir_off + i * 64;
        if off + 64 > b.len() {
            break;
        }
        let name = String::from_utf8_lossy(&b[off..off + 56]).trim_matches('\0').to_string();
        let fpos = u32::from_le_bytes(b[off + 56..off + 60].try_into().unwrap_or([0; 4]));
        let fsz = u32::from_le_bytes(b[off + 60..off + 64].try_into().unwrap_or([0; 4]));
        rows.push(ArchSecRow {
            col1: name,
            col2: format!("#{}", i),
            col3: format_size(fsz as u64),
            col4: format!("0x{:08X}", fpos),
        });
    }
}

fn parse_vpk(b: &[u8], kv: &mut Vec<(String, String)>) {
    if b.len() >= 12 {
        let ver = u32::from_le_bytes(b[4..8].try_into().unwrap_or([0; 4]));
        let tree_sz = u32::from_le_bytes(b[8..12].try_into().unwrap_or([0; 4]));
        kv.push(("VALVE VPK VERSION".into(), format!("v{}", ver)));
        kv.push(("DIRECTORY TREE SIZE".into(), format_size(tree_sz as u64)));
    }
}

fn parse_unix_ar(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    let mut pos = 8usize;
    let mut idx = 0usize;
    while pos + 60 <= b.len() && rows.len() < 1000 {
        let name = String::from_utf8_lossy(&b[pos..pos + 16]).trim().trim_end_matches('/').to_string();
        let sz_s = String::from_utf8_lossy(&b[pos + 48..pos + 58]).trim().to_string();
        let sz = sz_s.parse::<usize>().unwrap_or(0);
        rows.push(ArchSecRow {
            col1: name,
            col2: format!("#{}", idx),
            col3: format_size(sz as u64),
            col4: format!("0x{:08X}", pos),
        });
        idx += 1;
        pos = pos.saturating_add(60 + sz + (sz % 2));
    }
    kv.push(("AR MEMBERS".into(), rows.len().to_string()));
}

fn parse_android_dex(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    if b.len() < 112 {
        return;
    }
    let ver = String::from_utf8_lossy(&b[4..7]).to_string();
    let file_sz = u32::from_le_bytes(b[32..36].try_into().unwrap_or([0; 4]));
    let string_ids = u32::from_le_bytes(b[56..60].try_into().unwrap_or([0; 4]));
    let type_ids = u32::from_le_bytes(b[64..68].try_into().unwrap_or([0; 4]));
    let method_ids = u32::from_le_bytes(b[88..92].try_into().unwrap_or([0; 4]));
    let class_defs = u32::from_le_bytes(b[96..100].try_into().unwrap_or([0; 4]));
    kv.push(("DEX VERSION".into(), format!("DEX {}", ver)));
    kv.push(("DECLARED SIZE".into(), format_size(file_sz as u64)));
    kv.push(("STRINGS / TYPES".into(), format!("{} / {}", string_ids, type_ids)));
    kv.push(("METHODS / CLASSES".into(), format!("{} / {}", method_ids, class_defs)));

    // Extract Java/Kotlin class descriptors (L...;) from DEX string pool
    let txt = String::from_utf8_lossy(&b[..b.len().min(512 * 1024)]);
    let mut count = 0usize;
    for part in txt.split('\0') {
        if part.starts_with('L') && part.ends_with(';') && part.contains('/') && part.len() < 160 {
            let clean = part.trim_start_matches('L').trim_end_matches(';').replace('/', ".");
            rows.push(ArchSecRow {
                col1: clean,
                col2: "CLASS".into(),
                col3: format!("#{}", count),
                col4: "DEX".into(),
            });
            count += 1;
            if count >= 1500 {
                break;
            }
        }
    }
}

fn parse_pcap(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    if b.len() < 24 {
        return;
    }
    if b[0..4] == [0x0A, 0x0D, 0x0D, 0x0A] {
        kv.push(("CAPTURE FORMAT".into(), "PCAP-NG Next Generation Packet Capture".into()));
        return;
    }
    let le = match &b[0..4] {
        [0xD4, 0xC3, 0xB2, 0xA1] | [0x4D, 0x3C, 0xB2, 0xA1] => true,
        [0xA1, 0xB2, 0xC3, 0xD4] | [0xA1, 0xB2, 0x3C, 0x4D] => false,
        _ => return,
    };
    let rd16 = |o: usize| -> u16 {
        let s = [b[o], b[o + 1]];
        if le { u16::from_le_bytes(s) } else { u16::from_be_bytes(s) }
    };
    let rd32 = |o: usize| -> u32 {
        let s: [u8; 4] = b[o..o + 4].try_into().unwrap_or([0; 4]);
        if le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) }
    };
    let maj = rd16(4);
    let min = rd16(6);
    let snaplen = rd32(16);
    let link = rd32(20);
    kv.push(("PCAP VERSION".into(), format!("{}.{}", maj, min)));
    kv.push(("SNAPLEN / LINK".into(), format!("{} B · LinkType {}", snaplen, link)));

    let mut pos = 24usize;
    let mut pkt_no = 1usize;
    while pos + 16 <= b.len() && rows.len() < 2000 {
        let ts_sec = rd32(pos);
        let ts_us = rd32(pos + 4);
        let incl_len = rd32(pos + 8) as usize;
        let orig_len = rd32(pos + 12);
        pos += 16;
        if pos + incl_len > b.len() {
            break;
        }
        let frame = &b[pos..pos + incl_len];
        let (proto, endpoints) = decode_eth_ip(frame);
        rows.push(ArchSecRow {
            col1: format!("#{}  {}.{:06}", pkt_no, ts_sec, ts_us),
            col2: proto,
            col3: endpoints,
            col4: format!("{} B", orig_len),
        });
        pkt_no += 1;
        pos += incl_len;
    }
    kv.push(("PARSED PACKETS".into(), rows.len().to_string()));
}

fn decode_eth_ip(frame: &[u8]) -> (String, String) {
    if frame.len() < 14 {
        return ("RAW".into(), format!("{} bytes", frame.len()));
    }
    let ethertype = u16::from_be_bytes([frame[12], frame[13]]);
    if ethertype == 0x0800 && frame.len() >= 34 {
        let proto = match frame[23] {
            1 => "ICMP",
            6 => "TCP",
            17 => "UDP",
            _ => "IPv4",
        };
        let src = format!("{}.{}.{}.{}", frame[26], frame[27], frame[28], frame[29]);
        let dst = format!("{}.{}.{}.{}", frame[30], frame[31], frame[32], frame[33]);
        (proto.into(), format!("{} → {}", src, dst))
    } else if ethertype == 0x0806 {
        ("ARP".into(), "Address Resolution Protocol".into())
    } else if ethertype == 0x86DD {
        ("IPv6".into(), "IPv6 Frame".into())
    } else {
        (format!("0x{:04X}", ethertype), "Ethernet Frame".into())
    }
}

fn parse_torrent(b: &[u8], kv: &mut Vec<(String, String)>, rows: &mut Vec<ArchSecRow>) {
    let txt = String::from_utf8_lossy(b);
    if let Some(ann) = bencode_find_str(b, b"announce") {
        kv.push(("TRACKER ANNOUNCE".into(), ann));
    }
    if let Some(name) = bencode_find_str(b, b"name") {
        kv.push(("TORRENT NAME".into(), name.clone()));
        if rows.is_empty() {
            rows.push(ArchSecRow {
                col1: name,
                col2: "ROOT".into(),
                col3: format_size(b.len() as u64),
                col4: "Bencode".into(),
            });
        }
    }
    if let Some(comment) = bencode_find_str(b, b"comment") {
        kv.push(("COMMENT".into(), comment));
    }
    if let Some(by) = bencode_find_str(b, b"created by") {
        kv.push(("CREATED BY".into(), by));
    }
    let _ = txt;
}

fn bencode_find_str(b: &[u8], key: &[u8]) -> Option<String> {
    let needle = format!("{}:{}", key.len(), String::from_utf8_lossy(key));
    let nb = needle.as_bytes();
    let pos = b.windows(nb.len()).position(|w| w == nb)?;
    let rest = &b[pos + nb.len()..];
    let colon = rest.iter().position(|&c| c == b':')?;
    let len: usize = std::str::from_utf8(&rest[..colon]).ok()?.parse().ok()?;
    let start = colon + 1;
    if start + len <= rest.len() {
        Some(String::from_utf8_lossy(&rest[start..start + len]).into_owned())
    } else {
        None
    }
}

fn parse_cert_or_key(
    b: &[u8],
    kv: &mut Vec<(String, String)>,
    preview_title: &mut String,
    preview_text: &mut String,
) {
    let mut h = Sha256::new();
    h.update(b);
    let fp: String = h
        .finalize()
        .iter()
        .map(|x| format!("{:02X}", x))
        .collect::<Vec<_>>()
        .join(":");
    kv.push(("SHA-256 FINGERPRINT".into(), fp));

    let text = String::from_utf8_lossy(b);
    let pem_blocks: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let t = l.trim();
            t.strip_prefix("-----BEGIN ")
                .and_then(|r| r.strip_suffix("-----"))
                .map(|s| s.to_string())
        })
        .collect();
    if !pem_blocks.is_empty() {
        kv.push(("ENCODING".into(), "PEM / ASCII-Armored".into()));
        kv.push(("PEM BLOCKS".into(), pem_blocks.join(", ")));
        *preview_title = "PEM / ARMORED CONTENT".into();
        *preview_text = text.into_owned();
    } else if b.first() == Some(&0x30) {
        kv.push(("ENCODING".into(), "ASN.1 DER Binary Sequence (0x30)".into()));
    }
}

pub fn render_archive_security_viewer(ui: &mut Ui, state: &mut ArchiveSecurityState, p: &Palette) {
    egui::Frame::NONE
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(14, 8))
        .stroke(Stroke::new(1.0, p.border_subtle))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if !state.items.is_empty()
                    && pill_button(
                        ui,
                        &format!("ITEMS ({})", state.items.len()),
                        state.tab == ArchSecTab::Items,
                        p,
                    )
                    .clicked()
                {
                    state.tab = ArchSecTab::Items;
                }
                if pill_button(ui, "OVERVIEW", state.tab == ArchSecTab::Overview, p).clicked() {
                    state.tab = ArchSecTab::Overview;
                }
                if !state.preview_text.is_empty()
                    && pill_button(ui, "PREVIEW", state.tab == ArchSecTab::Preview, p).clicked()
                {
                    state.tab = ArchSecTab::Preview;
                }
                if pill_button(ui, "HEX", state.tab == ArchSecTab::Hex, p).clicked() {
                    state.tab = ArchSecTab::Hex;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    pill_search_bar(
                        ui,
                        &mut state.search_query,
                        "Filter files / packets / classes...",
                        240.0,
                        false,
                        p,
                    );
                });
            });
        });

    let q = state.search_query.trim().to_ascii_lowercase();
    let mut clicked_zip_entry: Option<String> = None;

    ScrollArea::vertical()
        .id_salt(("arch_sec_scroll", &state.path, state.tab as u8))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            crate::viewers::text_common::handle_middle_or_alt_pan(ui);
            egui::Frame::NONE
                .inner_margin(Margin::symmetric(20, 14))
                .show(ui, |ui| match state.tab {
                    ArchSecTab::Overview => {
                        ui.label(
                            RichText::new("CONTAINER / SECURITY / PACKAGE SUMMARY")
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(8.0);
                        egui::Grid::new(("arch_kv", &state.path))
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
                    ArchSecTab::Items => {
                        ui.label(
                            RichText::new(&state.items_title)
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(8.0);
                        egui::Grid::new(("arch_items", &state.path))
                            .num_columns(4)
                            .spacing([18.0, 5.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for h in &state.items_headers {
                                    ui.label(RichText::new(h).monospace().size(10.5).strong().color(p.text_secondary));
                                }
                                ui.end_row();
                                for row in state
                                    .items
                                    .iter()
                                    .filter(|r| {
                                        q.is_empty()
                                            || r.col1.to_ascii_lowercase().contains(&q)
                                            || r.col2.to_ascii_lowercase().contains(&q)
                                            || r.col3.to_ascii_lowercase().contains(&q)
                                    })
                                    .take(1500)
                                {
                                    if state.is_zip_archive && !row.col1.ends_with('/') {
                                        let r = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&row.col1)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(p.accent),
                                                )
                                                .sense(egui::Sense::click()),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand);
                                        if r.clicked() {
                                            clicked_zip_entry = Some(row.col1.clone());
                                        }
                                    } else {
                                        ui.label(RichText::new(&row.col1).monospace().size(11.0).color(p.text_primary));
                                    }
                                    ui.label(RichText::new(&row.col2).monospace().size(11.0).color(p.accent));
                                    ui.label(RichText::new(&row.col3).monospace().size(11.0).color(p.text_primary));
                                    ui.label(RichText::new(&row.col4).monospace().size(11.0).color(p.text_muted));
                                    ui.end_row();
                                }
                            });
                    }
                    ArchSecTab::Preview => {
                        ui.label(
                            RichText::new(&state.preview_title)
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(8.0);
                        egui::Frame::NONE
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0, p.border_subtle))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                for line in state.preview_text.lines().take(2000) {
                                    ui.label(RichText::new(line).monospace().size(11.0).color(p.text_primary));
                                }
                            });
                    }
                    ArchSecTab::Hex => {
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

    if let Some(member) = clicked_zip_entry {
        state.preview_zip_member(&member);
    }
}

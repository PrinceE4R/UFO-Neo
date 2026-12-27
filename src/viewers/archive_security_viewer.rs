use crate::detector::ArchiveSecurityKind;
use crate::theme::{pill_button, pill_search_bar, Palette};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Margin, RichText, ScrollArea, Stroke, Ui,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractableKind {
    None,
    Zip,
    Tar,
    TarGz,
    External7z,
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
    pub extractable: ExtractableKind,
    pub password: String,
    pub show_password: bool,
    pub needs_password: bool,
    pub password_error: Option<String>,
    pub pending_open_path: Option<PathBuf>,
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
        let mut extractable = ExtractableKind::None;
        let mut needs_password = false;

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
                    extractable = ExtractableKind::Zip;
                    items_title = "ARCHIVE CONTENTS (CLICK ANY FILE TO OPEN AS NEW TAB)".into();
                    items_headers = ["PATH".into(), "METHOD".into(), "UNCOMPRESSED".into(), "COMPRESSED".into()];
                    needs_password = parse_zip_entries(path, &bytes, &mut summary_kv, &mut items);
                } else if ext == "tar" || (bytes.len() > 265 && &bytes[257..262] == b"ustar") {
                    extractable = ExtractableKind::Tar;
                    items_title = "TAR ARCHIVE CONTENTS (CLICK ANY FILE TO OPEN AS NEW TAB)".into();
                    items_headers = ["PATH".into(), "TYPE".into(), "SIZE".into(), "MODE".into()];
                    parse_tar_entries(&bytes, &mut summary_kv, &mut items);
                } else if bytes.starts_with(&[0x1F, 0x8B]) {
                    summary_kv.push(("COMPRESSION".into(), "GZIP (RFC 1952)".into()));
                    if fname_low.ends_with(".tar.gz") || ext == "tgz" || ext == "unitypackage" {
                        extractable = ExtractableKind::TarGz;
                        let dec = GzDecoder::new(Cursor::new(&bytes));
                        let mut out = Vec::new();
                        let _ = dec.take(32 * 1024 * 1024).read_to_end(&mut out);
                        if out.len() >= 512 {
                            items_title = "TAR.GZ / UNITYPACKAGE CONTENTS (CLICK ANY FILE TO OPEN AS TAB)".into();
                            items_headers = ["PATH".into(), "TYPE".into(), "SIZE".into(), "MODE".into()];
                            parse_tar_entries(&out, &mut summary_kv, &mut items);
                        }
                    } else {
                        let dec = GzDecoder::new(Cursor::new(&bytes));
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
                    extractable = ExtractableKind::External7z;
                    items_title = "7-ZIP ARCHIVE CONTENTS (CLICK ANY FILE TO OPEN AS TAB)".into();
                    items_headers = ["PATH".into(), "TYPE".into(), "UNCOMPRESSED".into(), "COMPRESSED".into()];
                    let (enc, found) = list_via_7z_cli(path, "", &mut items);
                    needs_password = enc;
                    if found > 0 {
                        summary_kv.push(("ARCHIVE ENTRIES".into(), found.to_string()));
                    }
                } else if bytes.starts_with(b"Rar!") {
                    let ver = if bytes.len() >= 8 && bytes[6] == 0x01 { "RAR5" } else { "RAR4" };
                    summary_kv.push(("CONTAINER".into(), format!("WinRAR Archive ({})", ver)));
                    extractable = ExtractableKind::External7z;
                    items_title = "RAR ARCHIVE CONTENTS (CLICK ANY FILE TO OPEN AS TAB)".into();
                    items_headers = ["PATH".into(), "TYPE".into(), "UNCOMPRESSED".into(), "COMPRESSED".into()];
                    let (enc, found) = list_via_7z_cli(path, "", &mut items);
                    needs_password = enc;
                    if found > 0 {
                        summary_kv.push(("ARCHIVE ENTRIES".into(), found.to_string()));
                    }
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
                } else {
                    parse_game_asset_bytes(
                        &bytes,
                        &ext,
                        &mut summary_kv,
                        &mut items_title,
                        &mut items_headers,
                        &mut items,
                        &mut preview_title,
                        &mut preview_text,
                    );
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
            extractable,
            password: String::new(),
            show_password: false,
            needs_password,
            password_error: None,
            pending_open_path: None,
        }
    }

    pub fn unlock_archive_with_password(&mut self) {
        self.password_error = None;
        match self.extractable {
            ExtractableKind::External7z => {
                let mut new_items = Vec::new();
                let (enc, found) = list_via_7z_cli(&self.path, &self.password, &mut new_items);
                if found > 0 {
                    self.items = new_items;
                    self.needs_password = enc;
                    self.tab = ArchSecTab::Items;
                } else {
                    self.password_error = Some("Wrong password or 7z/unrar CLI not installed.".into());
                }
            }
            ExtractableKind::Zip => {
                // Verify password against first non-directory entry
                if let Some(first_file) = self.items.iter().find(|r| !r.col1.ends_with('/')).map(|r| r.col1.clone()) {
                    match self.extract_zip_bytes(&first_file) {
                        Ok(_) => {
                            self.password_error = None;
                        }
                        Err(e) => {
                            self.password_error = Some(e);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn extract_zip_bytes(&self, member_name: &str) -> Result<Vec<u8>, String> {
        let file = std::fs::File::open(&self.path).map_err(|e| format!("Cannot open archive: {}", e))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Invalid ZIP: {}", e))?;
        let attempt = if self.password.is_empty() {
            zip.by_name(member_name)
        } else {
            zip.by_name_decrypt(member_name, self.password.as_bytes())
        };
        match attempt {
            Ok(mut entry) => {
                let mut buf = Vec::new();
                entry
                    .read_to_end(&mut buf)
                    .map_err(|e| format!("Decryption/read failed (check password): {}", e))?;
                Ok(buf)
            }
            Err(e) => {
                // Fallback to 7z CLI for exotic ZIP encryption (e.g. Deflate64 / unsupported cipher)
                if let Ok(bytes) = extract_member_via_7z_cli(&self.path, member_name, &self.password) {
                    return Ok(bytes);
                }
                Err(format!("Password required or invalid ({})", e))
            }
        }
    }

    pub fn open_member_as_tab(&mut self, member_name: &str) {
        self.password_error = None;
        let data_res: Result<Vec<u8>, String> = match self.extractable {
            ExtractableKind::Zip => self.extract_zip_bytes(member_name),
            ExtractableKind::Tar => extract_tar_member_from_file(&self.path, member_name, false),
            ExtractableKind::TarGz => extract_tar_member_from_file(&self.path, member_name, true),
            ExtractableKind::External7z => extract_member_via_7z_cli(&self.path, member_name, &self.password),
            ExtractableKind::None => return,
        };
        match data_res {
            Ok(bytes) => {
                let mut h = Sha256::new();
                h.update(self.path.to_string_lossy().as_bytes());
                h.update(member_name.as_bytes());
                let hex: String = h.finalize().iter().take(8).map(|b| format!("{:02x}", b)).collect();
                let safe_name = Path::new(member_name)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("extracted_entry")
                    .replace([':', '*', '?', '"', '<', '>', '|'], "_");
                let out_dir = std::env::temp_dir().join("ufo-neo-archive-open").join(hex);
                let _ = std::fs::create_dir_all(&out_dir);
                let out_path = out_dir.join(safe_name);
                if std::fs::write(&out_path, &bytes).is_ok() {
                    self.pending_open_path = Some(out_path);
                } else {
                    self.password_error = Some("Failed to write temporary extracted file.".into());
                }
            }
            Err(err) => {
                self.needs_password = true;
                self.password_error = Some(err);
            }
        }
    }

    pub fn preview_zip_member(&mut self, member_name: &str) {
        if let Ok(buf) = self.extract_zip_bytes(member_name) {
            self.preview_title = format!("ARCHIVE MEMBER: {}", member_name);
            let sample = &buf[..buf.len().min(256 * 1024)];
            if sample.iter().take(2048).any(|&b| b == 0) {
                self.preview_text = format!(
                    "[Binary file inside archive — {} bytes]\nFirst 64 bytes:\n{}",
                    buf.len(),
                    sample.iter().take(64).map(|b| format!("{:02X}", b)).collect::<Vec<_>>().join(" ")
                );
            } else {
                self.preview_text = String::from_utf8_lossy(sample).into_owned();
            }
            self.tab = ArchSecTab::Preview;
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

trait ReadSeek: std::io::Read + std::io::Seek {}
impl<T: std::io::Read + std::io::Seek> ReadSeek for T {}

fn parse_zip_entries(
    path: &Path,
    b: &[u8],
    kv: &mut Vec<(String, String)>,
    rows: &mut Vec<ArchSecRow>,
) -> bool {
    let mut any_encrypted = false;
    // Open directly from disk when possible so large >64MB ZIPs also list all entries cleanly
    let mut handle_zip = |zip: &mut zip::ZipArchive<Box<dyn ReadSeek>>| {
        let total = zip.len();
        let mut total_uncomp = 0u64;
        for i in 0..total.min(5000) {
            if let Ok(f) = zip.by_index_raw(i) {
                let enc = f.encrypted();
                if enc {
                    any_encrypted = true;
                }
                total_uncomp = total_uncomp.saturating_add(f.size());
                let method = if enc {
                    format!("{:?} · LOCKED", f.compression())
                } else {
                    format!("{:?}", f.compression())
                };
                rows.push(ArchSecRow {
                    col1: f.name().to_string(),
                    col2: method,
                    col3: format_size(f.size()),
                    col4: format_size(f.compressed_size()),
                });
            }
        }
        kv.push(("ARCHIVE ENTRIES".into(), total.to_string()));
        kv.push(("TOTAL UNCOMPRESSED".into(), format_size(total_uncomp)));
        if any_encrypted {
            kv.push(("ENCRYPTION".into(), "PASSWORD PROTECTED (ZIPCRYPTO / AES)".into()));
        }
    };

    if let Ok(file) = std::fs::File::open(path) {
        let reader: Box<dyn ReadSeek> = Box::new(file);
        if let Ok(mut zip) = zip::ZipArchive::new(reader) {
            handle_zip(&mut zip);
            return any_encrypted;
        }
    }
    let reader: Box<dyn ReadSeek> = Box::new(Cursor::new(b.to_vec()));
    if let Ok(mut zip) = zip::ZipArchive::new(reader) {
        handle_zip(&mut zip);
    }
    any_encrypted
}

fn find_7z_binary() -> Option<PathBuf> {
    for c in [
        "7z",
        "7za",
        "7zz",
        r"C:\Program Files\7-Zip\7z.exe",
        r"C:\Program Files (x86)\7-Zip\7z.exe",
        "/usr/bin/7z",
        "/usr/local/bin/7z",
    ] {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
        #[cfg(target_os = "windows")]
        let probe = std::process::Command::new("where").arg(c).output();
        #[cfg(not(target_os = "windows"))]
        let probe = std::process::Command::new("which").arg(c).output();
        if let Ok(out) = probe {
            if out.status.success() {
                if let Some(first) = String::from_utf8_lossy(&out.stdout).lines().next() {
                    let t = first.trim();
                    if !t.is_empty() {
                        return Some(PathBuf::from(t));
                    }
                }
            }
        }
    }
    None
}

fn list_via_7z_cli(path: &Path, password: &str, rows: &mut Vec<ArchSecRow>) -> (bool, usize) {
    let Some(bin) = find_7z_binary() else {
        return (false, 0);
    };
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("l").arg("-slt");
    if password.is_empty() {
        cmd.arg("-p");
    } else {
        cmd.arg(format!("-p{}", password));
    }
    cmd.arg(path);
    let Ok(out) = cmd.output() else {
        return (false, 0);
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut any_enc = stderr.to_ascii_lowercase().contains("password")
        || stderr.to_ascii_lowercase().contains("encrypted");
    let mut cur_path = String::new();
    let mut cur_size = 0u64;
    let mut cur_packed = 0u64;
    let mut cur_enc = false;
    let mut cur_dir = false;
    let mut in_entries = false;

    for line in stdout.lines() {
        let t = line.trim();
        if t == "----------" {
            in_entries = true;
            continue;
        }
        if !in_entries {
            continue;
        }
        if t.is_empty() {
            if !cur_path.is_empty() {
                if cur_enc {
                    any_enc = true;
                }
                let display_path = if cur_dir && !cur_path.ends_with('/') {
                    format!("{}/", cur_path)
                } else {
                    cur_path.clone()
                };
                rows.push(ArchSecRow {
                    col1: display_path,
                    col2: if cur_dir {
                        "DIR".into()
                    } else if cur_enc {
                        "FILE · LOCKED".into()
                    } else {
                        "FILE".into()
                    },
                    col3: format_size(cur_size),
                    col4: format_size(cur_packed),
                });
                cur_path.clear();
                cur_size = 0;
                cur_packed = 0;
                cur_enc = false;
                cur_dir = false;
            }
            continue;
        }
        if let Some(v) = t.strip_prefix("Path = ") {
            cur_path = v.replace('\\', "/");
        } else if let Some(v) = t.strip_prefix("Size = ") {
            cur_size = v.parse().unwrap_or(0);
        } else if let Some(v) = t.strip_prefix("Packed Size = ") {
            cur_packed = v.parse().unwrap_or(0);
        } else if let Some(v) = t.strip_prefix("Encrypted = ") {
            cur_enc = v == "+";
        } else if let Some(v) = t.strip_prefix("Folder = ") {
            cur_dir = v == "+";
        }
    }
    if !cur_path.is_empty() {
        rows.push(ArchSecRow {
            col1: cur_path,
            col2: if cur_enc { "FILE · LOCKED".into() } else { "FILE".into() },
            col3: format_size(cur_size),
            col4: format_size(cur_packed),
        });
    }
    (any_enc, rows.len())
}

fn extract_member_via_7z_cli(path: &Path, member: &str, password: &str) -> Result<Vec<u8>, String> {
    let bin = find_7z_binary().ok_or_else(|| "7z CLI not found for 7z/RAR/AES extraction".to_string())?;
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("e").arg("-so");
    if password.is_empty() {
        cmd.arg("-p");
    } else {
        cmd.arg(format!("-p{}", password));
    }
    cmd.arg(path).arg(member);
    let out = cmd.output().map_err(|e| format!("7z exec error: {}", e))?;
    if out.status.success() && !out.stdout.is_empty() {
        Ok(out.stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.to_ascii_lowercase().contains("password") || err.to_ascii_lowercase().contains("wrong") {
            Err("Wrong password for encrypted archive.".into())
        } else {
            Err("Failed to extract member (check password or archive integrity).".into())
        }
    }
}

fn extract_tar_member_from_file(path: &Path, target: &str, gzipped: bool) -> Result<Vec<u8>, String> {
    let raw = std::fs::read(path).map_err(|e| format!("Read error: {}", e))?;
    let data = if gzipped {
        let dec = GzDecoder::new(Cursor::new(&raw));
        let mut out = Vec::new();
        let _ = dec.take(64 * 1024 * 1024).read_to_end(&mut out);
        out
    } else {
        raw
    };
    let mut pos = 0usize;
    while pos + 512 <= data.len() {
        let hdr = &data[pos..pos + 512];
        if hdr.iter().all(|&x| x == 0) {
            break;
        }
        let name = String::from_utf8_lossy(&hdr[0..100]).trim_matches('\0').trim().to_string();
        let sz_s = String::from_utf8_lossy(&hdr[124..136]).trim_matches('\0').trim().to_string();
        let size = u64::from_str_radix(&sz_s, 8).unwrap_or(0) as usize;
        let data_start = pos + 512;
        if name == target && data_start + size <= data.len() {
            return Ok(data[data_start..data_start + size].to_vec());
        }
        let blocks = (size + 511) / 512;
        pos = data_start.saturating_add(blocks * 512);
    }
    Err(format!("Entry '{}' not found in TAR archive", target))
}

/// Section 19: Game Development & Modding binary inspector
#[allow(clippy::too_many_arguments)]
fn parse_game_asset_bytes(
    b: &[u8],
    ext: &str,
    kv: &mut Vec<(String, String)>,
    items_title: &mut String,
    items_headers: &mut [String; 4],
    rows: &mut Vec<ArchSecRow>,
    preview_title: &mut String,
    preview_text: &mut String,
) {
    if b.len() >= 20 && b[0..4] == [0x03, 0x02, 0x23, 0x07] {
        // SPIR-V Shader Binary
        let ver = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let gen = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
        let bound = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
        kv.push(("SHADER FORMAT".into(), format!("SPIR-V {}.{}", (ver >> 16) & 0xFF, (ver >> 8) & 0xFF)));
        kv.push(("GENERATOR ID".into(), format!("0x{:08X}", gen)));
        kv.push(("ID BOUND".into(), bound.to_string()));
        kv.push(("WORDS".into(), (b.len() / 4).to_string()));
    } else if b.len() >= 24 && (&b[0..4] == b"TES4" || &b[0..4] == b"TES3") {
        // Bethesda Plugin (.esp / .esm / .esl)
        let magic = String::from_utf8_lossy(&b[0..4]);
        let hdr_sz = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
        let flags = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
        kv.push(("ENGINE".into(), format!("Bethesda Creation Engine ({})", magic)));
        kv.push(("PLUGIN FLAGS".into(), format!("0x{:08X}{}", flags, if flags & 1 != 0 { " (MASTER)" } else { "" })));
        *items_title = "BETHESDA RECORD GROUPS & MASTERS".into();
        *items_headers = ["TAG / MASTER".into(), "KIND".into(), "SIZE".into(), "OFFSET".into()];
        // Scan TES4 subrecords for MAST/CNAM/SNAM
        let mut p = 24usize;
        let end = (24 + hdr_sz).min(b.len());
        while p + 6 <= end {
            let tag = String::from_utf8_lossy(&b[p..p + 4]).to_string();
            let sz = u16::from_le_bytes([b[p + 4], b[p + 5]]) as usize;
            p += 6;
            if p + sz > end {
                break;
            }
            if tag == "MAST" {
                let s = String::from_utf8_lossy(&b[p..p + sz]).trim_matches('\0').to_string();
                rows.push(ArchSecRow { col1: s, col2: "MASTER".into(), col3: format_size(sz as u64), col4: format!("0x{:X}", p) });
            } else if tag == "CNAM" {
                kv.push(("AUTHOR".into(), String::from_utf8_lossy(&b[p..p + sz]).trim_matches('\0').to_string()));
            } else if tag == "SNAM" {
                kv.push(("DESCRIPTION".into(), String::from_utf8_lossy(&b[p..p + sz]).trim_matches('\0').to_string()));
            }
            p += sz;
        }
        // Scan top-level GRUP records
        let mut gp = end;
        while gp + 24 <= b.len() && rows.len() < 500 {
            if &b[gp..gp + 4] == b"GRUP" {
                let gsz = u32::from_le_bytes([b[gp + 4], b[gp + 5], b[gp + 6], b[gp + 7]]) as usize;
                let lbl = String::from_utf8_lossy(&b[gp + 8..gp + 12]).to_string();
                rows.push(ArchSecRow {
                    col1: lbl,
                    col2: "GRUP".into(),
                    col3: format_size(gsz as u64),
                    col4: format!("0x{:X}", gp),
                });
                if gsz < 24 { break; }
                gp += gsz;
            } else {
                break;
            }
        }
    } else if b.len() >= 36 && (&b[0..4] == b"BSA\0" || &b[0..4] == b"BTDX") {
        // Bethesda BSA / BA2 Archive
        let is_ba2 = &b[0..4] == b"BTDX";
        let ver = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        kv.push(("ARCHIVE FORMAT".into(), if is_ba2 { format!("Bethesda BA2 (v{})", ver) } else { format!("Bethesda BSA (v{})", ver) }));
        if !is_ba2 {
            let folders = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
            let files = u32::from_le_bytes([b[20], b[21], b[22], b[23]]);
            kv.push(("FOLDERS".into(), folders.to_string()));
            kv.push(("FILES".into(), files.to_string()));
        } else {
            let kind = String::from_utf8_lossy(&b[8..12]);
            let files = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
            kv.push(("BA2 TYPE".into(), kind.to_string()));
            kv.push(("FILES".into(), files.to_string()));
        }
    } else if b.len() >= 16 && b[0..4] == [0xC1, 0x83, 0x2A, 0x9E] {
        // Unreal Engine Package (.uasset / .umap)
        let legacy = i32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        kv.push(("ENGINE".into(), "Unreal Engine Package (0x9E2A83C1)".into()));
        kv.push(("LEGACY FILE VERSION".into(), legacy.to_string()));
    } else if b.len() >= 24 && (&b[0..4] == b"FSB5" || &b[0..4] == b"BKHD" || &b[0..4] == b"RIFF") {
        // FMOD / Wwise Audio Bank
        let magic = String::from_utf8_lossy(&b[0..4]);
        kv.push(("AUDIO BANK".into(), match magic.as_ref() {
            "FSB5" => "FMOD Sound Bank v5 (FSB5)".into(),
            "BKHD" => "Wwise SoundBank (BKHD)".into(),
            _ => "RIFF / Wwise WEM Audio".into(),
        }));
        if &b[0..4] == b"FSB5" {
            let num_samples = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
            kv.push(("SUB-SOUNDS".into(), num_samples.to_string()));
        }
    } else if b.len() >= 16 && (&b[0..4] == b"VBSP" || &b[0..4] == b"IBSP") {
        let magic = String::from_utf8_lossy(&b[0..4]);
        let ver = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        kv.push(("BSP MAP".into(), format!("{} Map (v{})", magic, ver)));
    } else if b.len() >= 16 && &b[0..4] == b"GVAS" {
        let save_ver = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        kv.push(("SAVE FORMAT".into(), format!("Unreal Engine GVAS Save (v{})", save_ver)));
    } else if b.len() >= 16 && &b[0..7] == b"HL2DEMO" {
        kv.push(("DEMO FORMAT".into(), "Valve Source Engine Replay (HL2DEMO)".into()));
    } else if !b.is_empty() && !b.iter().take(2048).any(|&x| x == 0) {
        *preview_title = format!("TEXT CONTENT (.{})", ext.to_ascii_uppercase());
        *preview_text = String::from_utf8_lossy(&b[..b.len().min(256 * 1024)]).into_owned();
    } else {
        kv.push(("SHANNON ENTROPY".into(), format!("{:.3} bits/byte", shannon_entropy(b))));
    }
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
        .stroke(Stroke::new(1.0_f32, p.border_subtle))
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

                if state.extractable != ExtractableKind::None {
                    if pill_button(
                        ui,
                        if state.needs_password || !state.password.is_empty() { "LOCKED · PASS" } else { "PASSWORD" },
                        state.needs_password,
                        p,
                    )
                    .clicked()
                    {
                        state.needs_password = !state.needs_password;
                    }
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

    // Optional Password Unlock Bar for encrypted ZIP / 7Z / RAR archives
    if state.needs_password && state.extractable != ExtractableKind::None {
        let mut do_unlock = false;
        egui::Frame::NONE
            .fill(p.bg_surface_alt)
            .inner_margin(Margin::symmetric(14, 7))
            .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.5)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ARCHIVE PASSWORD:")
                            .monospace()
                            .size(10.5)
                            .strong()
                            .color(p.accent),
                    );
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.password)
                            .password(!state.show_password)
                            .desired_width(220.0)
                            .hint_text("Enter password to unlock & open files..."),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        do_unlock = true;
                    }
                    if pill_button(
                        ui,
                        if state.show_password { "HIDE" } else { "SHOW" },
                        false,
                        p,
                    )
                    .clicked()
                    {
                        state.show_password = !state.show_password;
                    }
                    if pill_button(ui, "UNLOCK", true, p).clicked() {
                        do_unlock = true;
                    }
                    if let Some(ref err) = state.password_error {
                        ui.label(
                            RichText::new(err)
                                .monospace()
                                .size(10.5)
                                .color(Color32::from_rgb(0xFF, 0x5A, 0x5A)),
                        );
                    }
                });
            });
        if do_unlock {
            state.unlock_archive_with_password();
        }
    }

    let q = state.search_query.trim().to_ascii_lowercase();
    let mut clicked_open_entry: Option<String> = None;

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
                                    if state.extractable != ExtractableKind::None
                                        && !row.col1.ends_with('/')
                                        && row.col2 != "DIR"
                                    {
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
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text("Click to open directly in a new UFO Neo tab");
                                        if r.clicked() {
                                            clicked_open_entry = Some(row.col1.clone());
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
                            .stroke(Stroke::new(1.0_f32, p.border_subtle))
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

    if let Some(member) = clicked_open_entry {
        state.open_member_as_tab(&member);
    }
}

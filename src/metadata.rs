use chrono::{DateTime, Local};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FileMetadata {
    pub file_name: String,
    pub extension: String,
    pub directory: String,
    pub full_path: PathBuf,
    pub size_bytes: u64,
    pub size_human: String,
    pub created: String,
    pub modified: String,
    pub read_only: bool,
    pub sha256: String,
    pub entropy: f32,
    pub encoding: String,
    pub line_endings: String,
    pub line_count: usize,
    pub non_empty_lines: usize,
    pub max_line_len: usize,
    pub char_count: usize,
    pub word_count: usize,
    pub indent_style: String,
}

impl FileMetadata {
    pub fn from_file(
        path: &Path,
        bytes: &[u8],
        encoding: Option<&str>,
        line_endings: Option<&str>,
        text: Option<&str>,
    ) -> Self {
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("UNTITLED")
            .to_string();

        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        let directory = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "/".to_string());

        let fs_meta = std::fs::metadata(path).ok();
        let size_bytes = fs_meta
            .as_ref()
            .map(|m| m.len())
            .unwrap_or(bytes.len() as u64);
        let size_human = format_bytes(size_bytes);
        let modified = fs_meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(|st| {
                let dt: DateTime<Local> = st.into();
                dt.format("%d %b %Y %H:%M").to_string().to_uppercase()
            })
            .unwrap_or_else(|| "UNKNOWN".to_string());

        let created = fs_meta
            .as_ref()
            .and_then(|m| m.created().ok())
            .map(|st| {
                let dt: DateTime<Local> = st.into();
                dt.format("%d %b %Y %H:%M").to_string().to_uppercase()
            })
            .unwrap_or_else(|| "UNKNOWN".to_string());

        let read_only = fs_meta
            .as_ref()
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);

        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let digest = hasher.finalize();
        let sha256 = digest
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect::<String>();

        let entropy = compute_shannon_entropy(bytes);

        let (line_count, non_empty_lines, max_line_len, char_count, word_count, indent_style) =
            if let Some(t) = text {
                let mut lines = 0usize;
                let mut non_empty = 0usize;
                let mut max_len = 0usize;
                let mut tab_indents = 0usize;
                let mut space_indents = 0usize;
                let mut space_2 = 0usize;
                let mut space_4 = 0usize;
                for l in t.lines() {
                    lines += 1;
                    let c_len = l.chars().count();
                    if c_len > max_len {
                        max_len = c_len;
                    }
                    if !l.trim().is_empty() {
                        non_empty += 1;
                        if l.starts_with('\t') {
                            tab_indents += 1;
                        } else if l.starts_with("    ") {
                            space_indents += 1;
                            space_4 += 1;
                        } else if l.starts_with("  ") {
                            space_indents += 1;
                            space_2 += 1;
                        }
                    }
                }
                let indent = if tab_indents > 0 && space_indents > 0 {
                    "MIXED (TABS + SPACES)".to_string()
                } else if tab_indents > 0 {
                    "TABS".to_string()
                } else if space_4 >= space_2 && space_4 > 0 {
                    "4 SPACES".to_string()
                } else if space_2 > 0 {
                    "2 SPACES".to_string()
                } else {
                    "NONE".to_string()
                };
                let chars = t.chars().count();
                let words = t.split_whitespace().count();
                (lines, non_empty, max_len, chars, words, indent)
            } else {
                (0, 0, 0, 0, 0, "N/A".to_string())
            };

        Self {
            file_name,
            extension,
            directory,
            full_path: path.to_path_buf(),
            size_bytes,
            size_human,
            created,
            modified,
            read_only,
            sha256,
            entropy,
            encoding: encoding.unwrap_or("BINARY").to_string(),
            line_endings: line_endings.unwrap_or("N/A").to_string(),
            line_count,
            non_empty_lines,
            max_line_len,
            char_count,
            word_count,
            indent_style,
        }
    }
}

fn compute_shannon_entropy(bytes: &[u8]) -> f32 {
    if bytes.is_empty() {
        return 0.0;
    }
    // Sample up to 256 KB for instant calculation on large files
    let sample = if bytes.len() > 262_144 {
        &bytes[..262_144]
    } else {
        bytes
    };
    let mut counts = [0u32; 256];
    for &b in sample {
        counts[b as usize] += 1;
    }
    let total = sample.len() as f32;
    let mut h = 0.0f32;
    for &c in &counts {
        if c > 0 {
            let p = c as f32 / total;
            h -= p * p.log2();
        }
    }
    h
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn format_number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

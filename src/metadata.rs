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
    pub modified: String,
    pub sha256: String,
    pub encoding: String,
    pub line_endings: String,
    pub line_count: usize,
    pub char_count: usize,
    pub word_count: usize,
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

        let size_bytes = bytes.len() as u64;
        let size_human = format_bytes(size_bytes);

        let modified = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .map(|st| {
                let dt: DateTime<Local> = st.into();
                dt.format("%d %b %Y %H:%M").to_string().to_uppercase()
            })
            .unwrap_or_else(|| "UNKNOWN".to_string());

        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let digest = hasher.finalize();
        let sha256 = digest.iter().map(|b| format!("{:02x}", b)).collect::<String>();

        let (line_count, char_count, word_count) = if let Some(t) = text {
            let lines = if t.is_empty() { 0 } else { t.lines().count() };
            let chars = t.chars().count();
            let words = t.split_whitespace().count();
            (lines, chars, words)
        } else {
            (0, 0, 0)
        };

        Self {
            file_name,
            extension,
            directory,
            full_path: path.to_path_buf(),
            size_bytes,
            size_human,
            modified,
            sha256,
            encoding: encoding.unwrap_or("BINARY").to_string(),
            line_endings: line_endings.unwrap_or("N/A").to_string(),
            line_count,
            char_count,
            word_count,
        }
    }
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

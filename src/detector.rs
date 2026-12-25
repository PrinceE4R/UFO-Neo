use std::path::Path;

/// Specific text format handlers implemented in Phase 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    PlainText,
    Markdown,
    Mdx,
    Html,
    Rst,
    AsciiDoc,
    Rtf,
    Latex,
    Typst,
    Log,
    Nfo,
    Wiki,
    OrgMode,
    WebArchive,
    FictionBook,
    Email,
    Mailbox,
    VCard,
    Calendar,
    SourceCode,
}

impl TextKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::PlainText => "Plain Text",
            Self::Markdown => "Markdown",
            Self::Mdx => "Markdown + JSX",
            Self::Html => "HTML Document",
            Self::Rst => "reStructuredText",
            Self::AsciiDoc => "AsciiDoc",
            Self::Rtf => "Rich Text Format",
            Self::Latex => "LaTeX",
            Self::Typst => "Typst",
            Self::Log => "Log File",
            Self::Nfo => "NFO / ANSI Art",
            Self::Wiki => "Wiki Markup",
            Self::OrgMode => "Emacs Org-Mode",
            Self::WebArchive => "Web Archive (MHTML)",
            Self::FictionBook => "FictionBook (FB2)",
            Self::Email => "Email Message (EML)",
            Self::Mailbox => "Mailbox (MBOX)",
            Self::VCard => "vCard Contact",
            Self::Calendar => "iCalendar / vCalendar",
            Self::SourceCode => "Source / Structured Text",
        }
    }

    pub fn has_rich_view(self) -> bool {
        !matches!(self, Self::PlainText | Self::SourceCode | Self::Nfo)
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::PlainText => "TXT",
            Self::Markdown => "MD",
            Self::Mdx => "MDX",
            Self::Html => "HTML",
            Self::Rst => "RST",
            Self::AsciiDoc => "ADOC",
            Self::Rtf => "RTF",
            Self::Latex => "TEX",
            Self::Typst => "TYP",
            Self::Log => "LOG",
            Self::Nfo => "NFO",
            Self::Wiki => "WIKI",
            Self::OrgMode => "ORG",
            Self::WebArchive => "MHTML",
            Self::FictionBook => "FB2",
            Self::Email => "EML",
            Self::Mailbox => "MBOX",
            Self::VCard => "VCF",
            Self::Calendar => "ICS",
            Self::SourceCode => "CODE",
        }
    }
}

/// High-level format classification across the UFO-Neo roadmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileFormat {
    Text {
        kind: TextKind,
        language: String,
    },
    UnsupportedPhase {
        category: &'static str,
        format_name: String,
        planned_phase: &'static str,
    },
}

impl FileFormat {
    pub fn type_label(&self, ext: &str) -> String {
        let ext_upper = if ext.is_empty() {
            String::new()
        } else {
            format!(" / .{}", ext.to_uppercase())
        };
        match self {
            Self::Text { kind, .. } => format!("{}{}", kind.display_name().to_uppercase(), ext_upper),
            Self::UnsupportedPhase { format_name, .. } => {
                format!("{}{}", format_name.to_uppercase(), ext_upper)
            }
        }
    }

    pub fn language_label(&self) -> String {
        match self {
            Self::Text { language, .. } => language.to_uppercase(),
            Self::UnsupportedPhase { category, .. } => category.to_uppercase(),
        }
    }
}

/// Detect file format using BOTH magic bytes (header inspection) and extension.
pub fn detect_format(path: &Path, bytes: &[u8]) -> FileFormat {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();

    // 1. Magic-byte detection for unambiguous binary formats first.
    if let Some(binary) = detect_by_magic_bytes(bytes, &ext) {
        return binary;
    }

    // 2. Check RTF magic header even if extension is unusual.
    if bytes.starts_with(b"{\\rtf") {
        return FileFormat::Text {
            kind: TextKind::Rtf,
            language: "RTF".into(),
        };
    }

    // 3. Section 1 text-based formats + HTML with rich renderer
    match ext.as_str() {
        "txt" => return text(TextKind::PlainText, "Plain Text"),
        "md" | "markdown" => return text(TextKind::Markdown, "Markdown"),
        "mdx" => return text(TextKind::Mdx, "MDX"),
        "html" | "htm" | "xhtml" => return text(TextKind::Html, "HTML"),
        "rst" => return text(TextKind::Rst, "reStructuredText"),
        "adoc" | "asciidoc" => return text(TextKind::AsciiDoc, "AsciiDoc"),
        "rtf" => return text(TextKind::Rtf, "RTF"),
        "tex" | "latex" => return text(TextKind::Latex, "LaTeX"),
        "typ" => return text(TextKind::Typst, "Typst"),
        "log" => return text(TextKind::Log, "Log"),
        "nfo" => return text(TextKind::Nfo, "CP437 / NFO"),
        "wiki" => return text(TextKind::Wiki, "Wiki"),
        "org" => return text(TextKind::OrgMode, "Org-Mode"),
        "mht" | "mhtml" => return text(TextKind::WebArchive, "MHTML"),
        "fb2" => return text(TextKind::FictionBook, "FictionBook XML"),
        "eml" => return text(TextKind::Email, "RFC 5322 Email"),
        "mbox" => return text(TextKind::Mailbox, "MBOX Mailbox"),
        "vcf" => return text(TextKind::VCard, "vCard"),
        "ics" | "ical" | "vcs" => return text(TextKind::Calendar, "iCalendar"),
        _ => {}
    }

    // 4. Common source code, config, subtitle & structured text formats.
    if let Some(lang) = detect_source_language(&ext, filename) {
        if ext == "ts" && is_mpeg_ts(bytes) {
            return FileFormat::UnsupportedPhase {
                category: "Video",
                format_name: "MPEG Transport Stream".into(),
                planned_phase: "Phase 3 (Audio & Video)",
            };
        }
        return text(TextKind::SourceCode, lang);
    }

    // 5. Known non-text formats mapped to upcoming roadmap phases.
    if let Some(planned) = detect_upcoming_extension(&ext) {
        return planned;
    }

    // 6. Content heuristic: if no NUL bytes in the first 8 KB, treat as plain text.
    if looks_like_text(bytes) {
        let head = std::str::from_utf8(&bytes[..bytes.len().min(512)]).unwrap_or("");
        let head_low = head.to_ascii_lowercase();
        if head_low.contains("<!doctype html") || head_low.contains("<html") {
            return text(TextKind::Html, "HTML");
        }
        if head.contains("BEGIN:VCARD") {
            return text(TextKind::VCard, "vCard");
        }
        if head.contains("BEGIN:VCALENDAR") {
            return text(TextKind::Calendar, "iCalendar");
        }
        if head.starts_with("From ") && head.contains("\nFrom:") {
            return text(TextKind::Mailbox, "MBOX Mailbox");
        }
        return text(TextKind::PlainText, "Plain Text");
    }

    FileFormat::UnsupportedPhase {
        category: "Binary",
        format_name: if ext.is_empty() {
            "Binary Data".into()
        } else {
            format!("{} Binary", ext.to_uppercase())
        },
        planned_phase: "Phase 5 (Binary & Hex Inspector)",
    }
}

fn text(kind: TextKind, lang: &str) -> FileFormat {
    FileFormat::Text {
        kind,
        language: lang.to_string(),
    }
}

fn is_mpeg_ts(bytes: &[u8]) -> bool {
    bytes.len() >= 377 && bytes[0] == 0x47 && bytes[188] == 0x47 && bytes[376] == 0x47
}

pub fn looks_like_text(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let sample = &bytes[..bytes.len().min(8192)];
    sample.iter().filter(|&&b| b == 0).count() == 0
}

fn detect_by_magic_bytes(bytes: &[u8], ext: &str) -> Option<FileFormat> {
    if bytes.len() < 4 {
        return None;
    }
    if bytes.starts_with(b"%PDF-") {
        return Some(FileFormat::UnsupportedPhase {
            category: "Document",
            format_name: "PDF Document".into(),
            planned_phase: "Phase 2 (Rich Binary Documents)",
        });
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(FileFormat::UnsupportedPhase {
            category: "Image",
            format_name: "PNG Image".into(),
            planned_phase: "Phase 2 (Images & Vector)",
        });
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(FileFormat::UnsupportedPhase {
            category: "Image",
            format_name: "JPEG Image".into(),
            planned_phase: "Phase 2 (Images & Vector)",
        });
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(FileFormat::UnsupportedPhase {
            category: "Image",
            format_name: "GIF Image".into(),
            planned_phase: "Phase 2 (Images & Vector)",
        });
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(FileFormat::UnsupportedPhase {
            category: "Image",
            format_name: "WebP Image".into(),
            planned_phase: "Phase 2 (Images & Vector)",
        });
    }
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        let (cat, name, phase) = match ext {
            "docx" | "docm" | "dotx" | "dotm" => ("Document", "Microsoft Word (OOXML)", "Phase 2 (Rich Binary Documents)"),
            "odt" | "ods" | "odp" => ("Document", "OpenDocument Container", "Phase 2 (Rich Binary Documents)"),
            "xlsx" | "xlsm" => ("Spreadsheet", "Microsoft Excel (OOXML)", "Phase 4 (Spreadsheets & Data)"),
            "pptx" | "pptm" => ("Presentation", "Microsoft PowerPoint", "Phase 4 (Office & Presentations)"),
            "epub" => ("E-Book", "EPUB E-Book", "Phase 2 (Rich Binary Documents)"),
            "cbz" => ("Comic", "Comic Book ZIP", "Phase 2 (Images & Archives)"),
            "3mf" => ("3D / CAD", "3D Manufacturing Format", "Phase 4 (3D & CAD)"),
            _ => ("Archive", "ZIP Archive", "Phase 4 (Archives & Packages)"),
        };
        return Some(FileFormat::UnsupportedPhase {
            category: cat,
            format_name: name.into(),
            planned_phase: phase,
        });
    }
    if bytes.starts_with(b"\x7FELF") {
        return Some(FileFormat::UnsupportedPhase {
            category: "Executable",
            format_name: "ELF Binary".into(),
            planned_phase: "Phase 5 (Binary & Hex Inspector)",
        });
    }
    if bytes.starts_with(b"MZ") && matches!(ext, "exe" | "dll" | "sys" | "ocx" | "scr" | "com") {
        return Some(FileFormat::UnsupportedPhase {
            category: "Executable",
            format_name: "Windows PE Executable".into(),
            planned_phase: "Phase 5 (Binary & Hex Inspector)",
        });
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return Some(FileFormat::UnsupportedPhase {
            category: "Video",
            format_name: "ISO Base Media / MP4".into(),
            planned_phase: "Phase 3 (Audio & Video)",
        });
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(FileFormat::UnsupportedPhase {
            category: "Video",
            format_name: "Matroska / WebM".into(),
            planned_phase: "Phase 3 (Audio & Video)",
        });
    }
    if bytes.starts_with(b"SQLite format 3\0") {
        return Some(FileFormat::UnsupportedPhase {
            category: "Database",
            format_name: "SQLite 3 Database".into(),
            planned_phase: "Phase 4 (Spreadsheets & Data)",
        });
    }
    None
}

fn detect_source_language(ext: &str, filename: &str) -> Option<&'static str> {
    match filename {
        "Dockerfile" => return Some("Dockerfile"),
        "Makefile" | "GNUmakefile" => return Some("Makefile"),
        "CMakeLists.txt" => return Some("CMake"),
        "Cargo.toml" => return Some("TOML"),
        ".gitignore" | ".gitattributes" | ".editorconfig" | ".env" | ".bashrc" | ".zshrc" => {
            return Some("Config")
        }
        _ => {}
    }

    let lang = match ext {
        "rs" => "Rust",
        "c" | "h" => "C",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "C++",
        "cs" => "C#",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "py" | "pyw" => "Python",
        "js" | "mjs" | "cjs" | "jsx" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "go" => "Go",
        "php" => "PHP",
        "rb" => "Ruby",
        "lua" => "Lua",
        "swift" => "Swift",
        "zig" => "Zig",
        "sh" | "bash" | "zsh" | "fish" => "Shell",
        "ps1" | "psm1" | "psd1" => "PowerShell",
        "bat" | "cmd" => "Batch",
        "css" | "scss" | "sass" | "less" => "CSS",
        "json" | "jsonc" | "json5" | "webmanifest" => "JSON",
        "xml" | "xsl" | "xslt" | "xsd" | "xaml" | "svg" => "XML",
        "yaml" | "yml" => "YAML",
        "toml" => "TOML",
        "ini" | "cfg" | "conf" | "properties" | "env" => "Config",
        "sql" | "plsql" => "SQL",
        "csv" | "tsv" => "Delimited Data",
        "srt" | "vtt" | "ass" | "ssa" | "sbv" | "lrc" => "Subtitles",
        "diff" | "patch" => "Diff / Patch",
        "glsl" | "hlsl" | "wgsl" | "vert" | "frag" | "shader" => "Shader",
        "gd" | "tscn" | "tres" => "Godot",
        "graphql" | "gql" => "GraphQL",
        "proto" => "Protobuf",
        "tf" | "hcl" => "HCL / Terraform",
        "cmake" | "mk" | "gradle" => "Build Script",
        "reg" | "inf" | "service" | "desktop" => "System Config",
        "pem" | "crt" | "csr" | "pub" => "Certificate / Key",
        _ => return None,
    };
    Some(lang)
}

fn detect_upcoming_extension(ext: &str) -> Option<FileFormat> {
    let (cat, name, phase) = match ext {
        "pdf" => ("Document", "PDF Document", "Phase 2 (Rich Binary Documents)"),
        "doc" | "docx" | "docm" | "dotx" | "dotm" => ("Document", "Microsoft Word", "Phase 2 (Rich Binary Documents)"),
        "odt" | "fodt" => ("Document", "OpenDocument Text", "Phase 2 (Rich Binary Documents)"),
        "epub" | "mobi" | "azw" | "azw3" => ("E-Book", "E-Book Archive", "Phase 2 (Rich Binary Documents)"),
        "djvu" | "xps" | "oxps" | "pages" | "wps" | "chm" | "hlp" | "msg" | "webarchive" => {
            ("Document", "Binary Document", "Phase 2 (Rich Binary Documents)")
        }
        "cbr" | "cbz" | "cb7" | "cbt" => ("Comic", "Comic Book Archive", "Phase 2 (Images & Archives)"),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "avif"
        | "jxl" | "psd" | "ico" | "tga" | "exr" | "hdr" => {
            ("Image", "Raster Image", "Phase 2 (Images & Vector)")
        }
        "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "mid" | "midi" => {
            ("Audio", "Audio File", "Phase 3 (Audio & Video)")
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" => {
            ("Video", "Video File", "Phase 3 (Audio & Video)")
        }
        "obj" | "fbx" | "glb" | "gltf" | "stl" | "ply" | "step" | "stp" | "iges" | "igs"
        | "3mf" | "blend" | "usd" | "usdz" | "dxf" | "dwg" => {
            ("3D / CAD", "3D Model / CAD", "Phase 4 (3D & CAD)")
        }
        "xlsx" | "xls" | "ods" | "parquet" | "sqlite" | "sqlite3" | "db" => {
            ("Data", "Spreadsheet / Database", "Phase 4 (Spreadsheets & Data)")
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "iso" => {
            ("Archive", "Compressed Archive", "Phase 4 (Archives & Packages)")
        }
        "ttf" | "otf" | "woff" | "woff2" => ("Font", "Font File", "Phase 5 (Fonts & System)"),
        _ => return None,
    };
    Some(FileFormat::UnsupportedPhase {
        category: cat,
        format_name: name.into(),
        planned_phase: phase,
    })
}

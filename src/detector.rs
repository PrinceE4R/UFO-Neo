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

/// Specific raster image & photography formats implemented in Phase 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
    Tiff,
    Tga,
    Pnm,
    Ico,
    Qoi,
    Exr,
    Hdr,
    Dds,
    Psd,
    Ora,
    Kra,
    Xcf,
    Pcx,
    Ktx,
    Astc,
    Pvr,
    GpuTexture,
    Avif,
    Jxl,
    Jpeg2000,
    CameraRaw,
    NextGenImage,
}

impl ImageKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Png => "PNG Image",
            Self::Jpeg => "JPEG Image",
            Self::Webp => "WebP Image",
            Self::Gif => "GIF Image",
            Self::Bmp => "Bitmap (BMP)",
            Self::Tiff => "TIFF Image",
            Self::Tga => "Targa (TGA)",
            Self::Pnm => "Netpbm Image",
            Self::Ico => "Windows Icon (ICO)",
            Self::Qoi => "QOI Image",
            Self::Exr => "OpenEXR HDR",
            Self::Hdr => "Radiance HDR",
            Self::Dds => "DirectDraw Surface (DDS)",
            Self::Psd => "Photoshop Document (PSD)",
            Self::Ora => "OpenRaster Layered Image",
            Self::Kra => "Krita Project (KRA)",
            Self::Xcf => "GIMP Project (XCF)",
            Self::Pcx => "PCX Image",
            Self::Ktx => "Khronos Texture (KTX)",
            Self::Astc => "ASTC GPU Texture",
            Self::Pvr => "PowerVR Texture (PVR)",
            Self::GpuTexture => "GPU Compressed Texture",
            Self::Avif => "AVIF Image",
            Self::Jxl => "JPEG XL Image",
            Self::Jpeg2000 => "JPEG 2000 Image",
            Self::CameraRaw => "Camera RAW Photo",
            Self::NextGenImage => "HEIF / Next-Gen Image",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPG",
            Self::Webp => "WEBP",
            Self::Gif => "GIF",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Tga => "TGA",
            Self::Pnm => "PNM",
            Self::Ico => "ICO",
            Self::Qoi => "QOI",
            Self::Exr => "EXR",
            Self::Hdr => "HDR",
            Self::Dds => "DDS",
            Self::Psd => "PSD",
            Self::Ora => "ORA",
            Self::Kra => "KRA",
            Self::Xcf => "XCF",
            Self::Pcx => "PCX",
            Self::Ktx => "KTX",
            Self::Astc => "ASTC",
            Self::Pvr => "PVR",
            Self::GpuTexture => "TEX",
            Self::Avif => "AVIF",
            Self::Jxl => "JXL",
            Self::Jpeg2000 => "JP2",
            Self::CameraRaw => "RAW",
            Self::NextGenImage => "HEIF",
        }
    }

    pub fn is_hdr(self) -> bool {
        matches!(self, Self::Exr | Self::Hdr)
    }

    pub fn is_layered(self) -> bool {
        matches!(self, Self::Psd | Self::Ora | Self::Kra | Self::Xcf)
    }
}

/// High-level format classification across the UFO-Neo roadmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileFormat {
    Text {
        kind: TextKind,
        language: String,
    },
    Image {
        kind: ImageKind,
        format_name: String,
    },
    Pdf,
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
            Self::Image { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Pdf => format!("PDF DOCUMENT{}", ext_upper),
            Self::UnsupportedPhase { format_name, .. } => {
                format!("{}{}", format_name.to_uppercase(), ext_upper)
            }
        }
    }

    pub fn language_label(&self) -> String {
        match self {
            Self::Text { language, .. } => language.to_uppercase(),
            Self::Image { kind, .. } => kind.short_badge().to_string(),
            Self::Pdf => "PDF".to_string(),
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


    // 3b. PDF document format (Phase 3)
    if ext == "pdf" {
        return FileFormat::Pdf;
    }

    // 3c. Section 2 raster image & photography formats (Phase 2)
    if let Some(img_fmt) = detect_image_extension(&ext) {
        return img_fmt;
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

fn img(kind: ImageKind, name: &str) -> FileFormat {
    FileFormat::Image {
        kind,
        format_name: name.to_string(),
    }
}

fn detect_image_extension(ext: &str) -> Option<FileFormat> {
    let res = match ext {
        "png" => img(ImageKind::Png, "PNG Image"),
        "jpg" | "jpeg" | "jpe" | "jfif" => img(ImageKind::Jpeg, "JPEG Image"),
        "webp" => img(ImageKind::Webp, "WebP Image"),
        "gif" => img(ImageKind::Gif, "GIF Image"),
        "bmp" | "dib" => img(ImageKind::Bmp, "Bitmap (BMP)"),
        "tif" | "tiff" => img(ImageKind::Tiff, "TIFF Image"),
        "tga" | "icb" => img(ImageKind::Tga, "Targa (TGA)"),
        "ppm" | "pgm" | "pbm" | "pnm" | "pam" => img(ImageKind::Pnm, "Netpbm Image"),
        "ico" => img(ImageKind::Ico, "Windows Icon"),
        "qoi" => img(ImageKind::Qoi, "QOI Image"),
        "exr" => img(ImageKind::Exr, "OpenEXR HDR"),
        "hdr" => img(ImageKind::Hdr, "Radiance HDR"),
        "dds" => img(ImageKind::Dds, "DirectDraw Surface"),
        "psd" => img(ImageKind::Psd, "Photoshop Document"),
        "psb" => img(ImageKind::Psd, "Photoshop Large Document (PSB)"),
        "ora" => img(ImageKind::Ora, "OpenRaster Layered Image"),
        "kra" => img(ImageKind::Kra, "Krita Project"),
        "xcf" => img(ImageKind::Xcf, "GIMP Project"),
        "pcx" => img(ImageKind::Pcx, "PCX Image"),
        "ktx" | "ktx2" => img(ImageKind::Ktx, "Khronos Texture"),
        "astc" => img(ImageKind::Astc, "ASTC GPU Texture"),
        "basis" => img(ImageKind::GpuTexture, "Basis Universal Texture"),
        "pvr" => img(ImageKind::Pvr, "PowerVR Texture"),
        "heic" | "heif" => img(ImageKind::NextGenImage, "HEIF / HEIC Image"),
        "avif" => img(ImageKind::Avif, "AVIF Image"),
        "jxl" => img(ImageKind::Jxl, "JPEG XL Image"),
        "jp2" | "j2k" => img(ImageKind::Jpeg2000, "JPEG 2000 Image"),
        "raw" => img(ImageKind::CameraRaw, "Camera RAW Image"),
        "cr2" => img(ImageKind::CameraRaw, "Canon CR2 RAW"),
        "cr3" => img(ImageKind::CameraRaw, "Canon CR3 RAW"),
        "nef" => img(ImageKind::CameraRaw, "Nikon NEF RAW"),
        "arw" => img(ImageKind::CameraRaw, "Sony ARW RAW"),
        "dng" => img(ImageKind::CameraRaw, "Adobe DNG RAW"),
        "orf" => img(ImageKind::CameraRaw, "Olympus ORF RAW"),
        "rw2" => img(ImageKind::CameraRaw, "Panasonic RW2 RAW"),
        "raf" => img(ImageKind::CameraRaw, "Fujifilm RAF RAW"),
        "pef" => img(ImageKind::CameraRaw, "Pentax PEF RAW"),
        "srw" => img(ImageKind::CameraRaw, "Samsung SRW RAW"),
        "3fr" => img(ImageKind::CameraRaw, "Hasselblad 3FR RAW"),
        _ => return None,
    };
    Some(res)
}

fn detect_by_magic_bytes(bytes: &[u8], ext: &str) -> Option<FileFormat> {
    if bytes.len() < 4 {
        return None;
    }
    if bytes.starts_with(b"%PDF-") {
        return Some(FileFormat::Pdf);
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(img(ImageKind::Png, "PNG Image"));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(img(ImageKind::Jpeg, "JPEG Image"));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(img(ImageKind::Gif, "GIF Image"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(img(ImageKind::Webp, "WebP Image"));
    }
    if bytes.starts_with(b"8BPS") {
        let name = if ext == "psb" || (bytes.len() >= 6 && bytes[5] == 2) {
            "Photoshop Large Document (PSB)"
        } else {
            "Photoshop Document"
        };
        return Some(img(ImageKind::Psd, name));
    }
    if bytes.starts_with(b"gimp xcf ") {
        return Some(img(ImageKind::Xcf, "GIMP Project"));
    }
    if bytes.starts_with(&[0x76, 0x2F, 0x31, 0x01]) {
        return Some(img(ImageKind::Exr, "OpenEXR HDR"));
    }
    if bytes.starts_with(b"#?RADIANCE") || bytes.starts_with(b"#?RGBE") {
        return Some(img(ImageKind::Hdr, "Radiance HDR"));
    }
    if bytes.starts_with(b"DDS ") {
        return Some(img(ImageKind::Dds, "DirectDraw Surface"));
    }
    if bytes.starts_with(b"qoif") {
        return Some(img(ImageKind::Qoi, "QOI Image"));
    }
    if bytes.starts_with(&[0x13, 0xAB, 0xA1, 0x5C]) {
        return Some(img(ImageKind::Astc, "ASTC GPU Texture"));
    }
    if bytes.starts_with(b"PVR\x03") {
        return Some(img(ImageKind::Pvr, "PowerVR Texture"));
    }
    if bytes.starts_with(&[0xFF, 0x0A])
        || (bytes.len() >= 12 && bytes[0..12] == [0x00, 0x00, 0x00, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A])
    {
        return Some(img(ImageKind::Jxl, "JPEG XL Image"));
    }
    if bytes.len() >= 12 && bytes[0..12] == [0x00, 0x00, 0x00, 0x0C, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A] {
        return Some(img(ImageKind::Jpeg2000, "JPEG 2000 Image"));
    }
    if bytes.len() >= 12 && &bytes[0..7] == b"\xABKTX 11" || (bytes.len() >= 12 && &bytes[0..7] == b"\xABKTX 20") {
        return Some(img(ImageKind::Ktx, "Khronos Texture"));
    }
    if bytes.starts_with(b"BM") && matches!(ext, "bmp" | "dib" | "") {
        return Some(img(ImageKind::Bmp, "Bitmap (BMP)"));
    }
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        if ext == "ora" {
            return Some(img(ImageKind::Ora, "OpenRaster Layered Image"));
        }
        if ext == "kra" {
            return Some(img(ImageKind::Kra, "Krita Project"));
        }
        let (cat, name, phase) = match ext {
            "docx" | "docm" | "dotx" | "dotm" => ("Document", "Microsoft Word (OOXML)", "Phase 3 (Rich Binary Documents)"),
            "odt" | "ods" | "odp" => ("Document", "OpenDocument Container", "Phase 3 (Rich Binary Documents)"),
            "xlsx" | "xlsm" => ("Spreadsheet", "Microsoft Excel (OOXML)", "Phase 4 (Spreadsheets & Data)"),
            "pptx" | "pptm" => ("Presentation", "Microsoft PowerPoint", "Phase 4 (Office & Presentations)"),
            "epub" => ("E-Book", "EPUB E-Book", "Phase 3 (Rich Binary Documents)"),
            "cbz" => ("Comic", "Comic Book ZIP", "Phase 3 (Comics & Archives)"),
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
        let brand = &bytes[8..12];
        if ext == "cr3" || brand == b"crx " {
            return Some(img(ImageKind::CameraRaw, "Canon CR3 RAW"));
        }
        if matches!(ext, "heic" | "heif") || matches!(brand, b"heic" | b"heix" | b"mif1" | b"msf1") {
            return Some(img(ImageKind::NextGenImage, "HEIF / HEIC Image"));
        }
        if ext == "avif" || matches!(brand, b"avif" | b"avis") {
            return Some(img(ImageKind::Avif, "AVIF Image"));
        }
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

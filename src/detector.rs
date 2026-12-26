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
    JupyterNotebook,
    HttpArchive,
    FeedXml,
    HttpRequest,
    JsonData,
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
            Self::JupyterNotebook => "Jupyter Notebook",
            Self::HttpArchive => "HTTP Archive (HAR)",
            Self::FeedXml => "RSS / Atom Feed",
            Self::HttpRequest => "HTTP / REST Request",
            Self::JsonData => "JSON / Source Map",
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
            Self::JupyterNotebook => "IPYNB",
            Self::HttpArchive => "HAR",
            Self::FeedXml => "FEED",
            Self::HttpRequest => "HTTP",
            Self::JsonData => "JSON",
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
    // Section 3: Vector Graphics, Drawing & Design (Phase 4)
    Svg,
    Illustrator,
    EpsPs,
    CorelDraw,
    Metafile,
    Fig,
    Sketch,
    Affinity,
    Xpm,
    Icns,
    Cur,
    Ani,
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
            Self::Svg => "SVG Vector Graphic",
            Self::Illustrator => "Adobe Illustrator Artwork",
            Self::EpsPs => "PostScript / EPS Vector",
            Self::CorelDraw => "CorelDRAW / CMX Vector",
            Self::Metafile => "Windows Metafile (EMF/WMF)",
            Self::Fig => "Figma / Xfig Drawing",
            Self::Sketch => "Sketch Design Document",
            Self::Affinity => "Affinity Design Document",
            Self::Xpm => "X PixMap (XPM)",
            Self::Icns => "Apple Icon Image (ICNS)",
            Self::Cur => "Windows Cursor (CUR)",
            Self::Ani => "Animated Windows Cursor (ANI)",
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
            Self::Svg => "SVG",
            Self::Illustrator => "AI",
            Self::EpsPs => "EPS",
            Self::CorelDraw => "CDR",
            Self::Metafile => "EMF",
            Self::Fig => "FIG",
            Self::Sketch => "SKETCH",
            Self::Affinity => "AFFINITY",
            Self::Xpm => "XPM",
            Self::Icns => "ICNS",
            Self::Cur => "CUR",
            Self::Ani => "ANI",
        }
    }

    pub fn is_hdr(self) -> bool {
        matches!(self, Self::Exr | Self::Hdr)
    }

    pub fn is_layered(self) -> bool {
        matches!(self, Self::Psd | Self::Ora | Self::Kra | Self::Xcf)
    }

    pub fn is_vector(self) -> bool {
        matches!(
            self,
            Self::Svg
                | Self::Illustrator
                | Self::EpsPs
                | Self::CorelDraw
                | Self::Metafile
                | Self::Fig
                | Self::Sketch
                | Self::Affinity
                | Self::Xpm
                | Self::Icns
                | Self::Cur
                | Self::Ani
        )
    }
}

/// Specific 3D model, mesh, scene, animation & Gaussian Splat formats implemented in Phase 5 (Section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model3DKind {
    Obj,
    Mtl,
    Fbx,
    Glb,
    Gltf,
    Stl,
    Ply,
    Splat,
    Spz,
    Ksplat,
    ThreeDs,
    Collada,
    Usd,
    Usdz,
    Alembic,
    Blend,
    Maya,
    Max,
    Cinema4d,
    LightWave,
    X3d,
    Vrml,
    Bvh,
    Md2,
    Md3,
    Md5Mesh,
    Smd,
    Vta,
    Iqm,
    GenericMesh,
    SceneFile,
    PointCache,
    AnimationData,
    SkeletonData,
    TextureAtlas,
}

impl Model3DKind {
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Obj => "OBJ",
            Self::Mtl => "MTL",
            Self::Fbx => "FBX",
            Self::Glb => "GLB",
            Self::Gltf => "GLTF",
            Self::Stl => "STL",
            Self::Ply => "PLY",
            Self::Splat => "SPLAT",
            Self::Spz => "SPZ",
            Self::Ksplat => "KSPLAT",
            Self::ThreeDs => "3DS",
            Self::Collada => "DAE",
            Self::Usd => "USD",
            Self::Usdz => "USDZ",
            Self::Alembic => "ABC",
            Self::Blend => "BLEND",
            Self::Maya => "MAYA",
            Self::Max => "MAX",
            Self::Cinema4d => "C4D",
            Self::LightWave => "LWO",
            Self::X3d => "X3D",
            Self::Vrml => "VRML",
            Self::Bvh => "BVH",
            Self::Md2 => "MD2",
            Self::Md3 => "MD3",
            Self::Md5Mesh => "MD5",
            Self::Smd => "SMD",
            Self::Vta => "VTA",
            Self::Iqm => "IQM",
            Self::GenericMesh => "MESH",
            Self::SceneFile => "SCENE",
            Self::PointCache => "CACHE",
            Self::AnimationData => "ANIM",
            Self::SkeletonData => "SKEL",
            Self::TextureAtlas => "ATLAS",
        }
    }
}

/// Specific audio & music formats implemented in Phase 7 (Section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioKind {
    Mp3,
    Wav,
    Flac,
    Ogg,
    Opus,
    M4a,
    Aac,
    Wma,
    Aiff,
    Alac,
    Caf,
    Mka,
    Ac3,
    Dts,
    Amr,
    Ape,
    WavPack,
    Midi,
    OtherAudio,
}

impl AudioKind {
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Mp3 => "MP3",
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::Ogg => "OGG",
            Self::Opus => "OPUS",
            Self::M4a => "M4A",
            Self::Aac => "AAC",
            Self::Wma => "WMA",
            Self::Aiff => "AIFF",
            Self::Alac => "ALAC",
            Self::Caf => "CAF",
            Self::Mka => "MKA",
            Self::Ac3 => "AC3",
            Self::Dts => "DTS",
            Self::Amr => "AMR",
            Self::Ape => "APE",
            Self::WavPack => "WV",
            Self::Midi => "MIDI",
            Self::OtherAudio => "AUDIO",
        }
    }
}

/// Specific video & movie formats implemented in Phase 7 (Section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoKind {
    Mp4,
    Mkv,
    Webm,
    Mov,
    Avi,
    Wmv,
    Flv,
    M4v,
    Mpeg,
    TransportStream,
    ThreeGp,
    Ogv,
    Vob,
    OtherVideo,
}

impl VideoKind {
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Mkv => "MKV",
            Self::Webm => "WEBM",
            Self::Mov => "MOV",
            Self::Avi => "AVI",
            Self::Wmv => "WMV",
            Self::Flv => "FLV",
            Self::M4v => "M4V",
            Self::Mpeg => "MPEG",
            Self::TransportStream => "TS",
            Self::ThreeGp => "3GP",
            Self::Ogv => "OGV",
            Self::Vob => "VOB",
            Self::OtherVideo => "VIDEO",
        }
    }
}

/// Specific compiled code, library, bytecode, executable & package formats (Section 10 / Phase 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryKind {
    PeExecutable,
    ElfBinary,
    MachO,
    Wasm,
    JavaClass,
    PythonBytecode,
    StaticLib,
    PackageArchive,
    DebugSymbols,
    GenericBinary,
}

impl BinaryKind {
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::PeExecutable => "PE/EXE",
            Self::ElfBinary => "ELF",
            Self::MachO => "MACHO",
            Self::Wasm => "WASM",
            Self::JavaClass => "CLASS",
            Self::PythonBytecode => "PYC",
            Self::StaticLib => "LIB",
            Self::PackageArchive => "PKG",
            Self::DebugSymbols => "PDB",
            Self::GenericBinary => "BIN",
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
    Image {
        kind: ImageKind,
        format_name: String,
    },
    Pdf,
    Model3D {
        kind: Model3DKind,
        format_name: String,
    },
    Audio {
        kind: AudioKind,
        format_name: String,
    },
    Video {
        kind: VideoKind,
        format_name: String,
    },
    Binary {
        kind: BinaryKind,
        format_name: String,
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
            Self::Image { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Pdf => format!("PDF DOCUMENT{}", ext_upper),
            Self::Model3D { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Audio { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Video { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Binary { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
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
            Self::Model3D { kind, .. } => kind.short_badge().to_string(),
            Self::Audio { kind, .. } => kind.short_badge().to_string(),
            Self::Video { kind, .. } => kind.short_badge().to_string(),
            Self::Binary { kind, .. } => kind.short_badge().to_string(),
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
        "ipynb" => return text(TextKind::JupyterNotebook, "Jupyter Notebook"),
        "har" => return text(TextKind::HttpArchive, "HAR"),
        "rss" | "atom" => return text(TextKind::FeedXml, "XML Feed"),
        "http" | "rest" => return text(TextKind::HttpRequest, "HTTP"),
        "json" | "jsonc" | "json5" | "webmanifest" | "map" => return text(TextKind::JsonData, "JSON"),
        _ => {}
    }


    // 3b. PDF document format (Phase 3)
    if ext == "pdf" {
        return FileFormat::Pdf;
    }

    // 3c. Section 2 & 3 raster image, photography, vector & design formats (Phases 2 & 4)
    if let Some(img_fmt) = detect_image_extension(&ext) {
        return img_fmt;
    }

    // 3d. Section 4 3D models, meshes, scenes, animation & Gaussian splats (Phase 5)
    if let Some(m3d_fmt) = detect_model3d_extension(&ext) {
        return m3d_fmt;
    }

    // 3e. Section 7 Audio & Music formats (Phase 7)
    if let Some(aud_fmt) = detect_audio_extension(&ext) {
        return aud_fmt;
    }

    // 3f. Section 8 Video & Movie formats (Phase 7)
    if let Some(vid_fmt) = detect_video_extension(&ext) {
        return vid_fmt;
    }

    // 3g. Section 10 Compiled Code, Libraries, Bytecode & Packages (Phase 8)
    if let Some(bin_fmt) = detect_binary_extension(&ext) {
        return bin_fmt;
    }

    // 4. Common source code, config, subtitle & structured text formats.
    if let Some(lang) = detect_source_language(&ext, filename) {
        if ext == "ts" && is_mpeg_ts(bytes) {
            return video(VideoKind::TransportStream, "MPEG Transport Stream");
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

fn model3d(kind: Model3DKind, format_name: &str) -> FileFormat {
    FileFormat::Model3D {
        kind,
        format_name: format_name.to_string(),
    }
}

fn detect_model3d_extension(ext: &str) -> Option<FileFormat> {
    let f = match ext {
        "obj" => model3d(Model3DKind::Obj, "Wavefront OBJ 3D Mesh"),
        "mtl" => model3d(Model3DKind::Mtl, "Wavefront MTL Material"),
        "fbx" => model3d(Model3DKind::Fbx, "Autodesk FBX 3D Scene"),
        "glb" => model3d(Model3DKind::Glb, "Binary glTF 2.0 Model"),
        "gltf" => model3d(Model3DKind::Gltf, "glTF 2.0 3D Scene"),
        "stl" => model3d(Model3DKind::Stl, "STL Stereolithography Mesh"),
        "ply" => model3d(Model3DKind::Ply, "PLY Mesh / Point Cloud / 3DGS"),
        "splat" => model3d(Model3DKind::Splat, "3D Gaussian Splat (.splat)"),
        "spz" => model3d(Model3DKind::Spz, "Compressed Gaussian Splat (.spz)"),
        "ksplat" => model3d(Model3DKind::Ksplat, "GaussianSplats3D (.ksplat)"),
        "3ds" => model3d(Model3DKind::ThreeDs, "3D Studio Mesh (.3ds)"),
        "dae" => model3d(Model3DKind::Collada, "COLLADA 3D Asset (.dae)"),
        "usd" | "usda" | "usdc" => model3d(Model3DKind::Usd, "Universal Scene Description"),
        "usdz" => model3d(Model3DKind::Usdz, "USDZ Universal Scene Archive"),
        "abc" => model3d(Model3DKind::Alembic, "Alembic 3D Cache (.abc)"),
        "blend" => model3d(Model3DKind::Blend, "Blender 3D Project (.blend)"),
        "ma" | "mb" => model3d(Model3DKind::Maya, "Autodesk Maya Scene"),
        "max" => model3d(Model3DKind::Max, "Autodesk 3ds Max Scene"),
        "c4d" => model3d(Model3DKind::Cinema4d, "Cinema 4D Project"),
        "lwo" | "lws" => model3d(Model3DKind::LightWave, "LightWave 3D Object / Scene"),
        "x3d" => model3d(Model3DKind::X3d, "Extensible 3D (X3D)"),
        "wrl" | "vrml" => model3d(Model3DKind::Vrml, "VRML 3D World"),
        "bvh" => model3d(Model3DKind::Bvh, "BVH Motion Capture Skeleton"),
        "md2" => model3d(Model3DKind::Md2, "Quake II MD2 Animated Model"),
        "md3" => model3d(Model3DKind::Md3, "Quake III MD3 Model"),
        "md5mesh" => model3d(Model3DKind::Md5Mesh, "id Tech 4 MD5 Skeletal Mesh"),
        "smd" => model3d(Model3DKind::Smd, "Source Engine SMD Model / Anim"),
        "vta" => model3d(Model3DKind::Vta, "Source Engine VTA Vertex Anim"),
        "iqm" => model3d(Model3DKind::Iqm, "Inter-Quake Model (IQM)"),
        "mesh" | "msh" => model3d(Model3DKind::GenericMesh, "3D Mesh File"),
        "model" => model3d(Model3DKind::GenericMesh, "3D Model File"),
        "scn" | "scene" => model3d(Model3DKind::SceneFile, "3D Scene File"),
        "mdd" | "cache" => model3d(Model3DKind::PointCache, "3D Point Cache"),
        "anim" => model3d(Model3DKind::AnimationData, "3D Animation Clip"),
        "skeleton" => model3d(Model3DKind::SkeletonData, "3D Skeleton Hierarchy"),
        "atlas" => model3d(Model3DKind::TextureAtlas, "Texture Atlas Definition"),
        _ => return None,
    };
    Some(f)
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
        // Section 3: Vector Graphics, Drawing & Design (Phase 4)
        "svg" => img(ImageKind::Svg, "SVG Vector Graphic"),
        "svgz" => img(ImageKind::Svg, "Compressed SVG (SVGZ)"),
        "ai" => img(ImageKind::Illustrator, "Adobe Illustrator Artwork"),
        "eps" => img(ImageKind::EpsPs, "Encapsulated PostScript (EPS)"),
        "ps" => img(ImageKind::EpsPs, "PostScript Document (PS)"),
        "cdr" => img(ImageKind::CorelDraw, "CorelDRAW Drawing (CDR)"),
        "cmx" => img(ImageKind::CorelDraw, "Corel Presentation Exchange (CMX)"),
        "emf" => img(ImageKind::Metafile, "Enhanced Metafile (EMF)"),
        "wmf" => img(ImageKind::Metafile, "Windows Metafile (WMF)"),
        "fig" => img(ImageKind::Fig, "Figma / Xfig Drawing"),
        "sketch" => img(ImageKind::Sketch, "Sketch Design Document"),
        "afdesign" => img(ImageKind::Affinity, "Affinity Designer Document"),
        "afphoto" => img(ImageKind::Affinity, "Affinity Photo Document"),
        "afpub" => img(ImageKind::Affinity, "Affinity Publisher Document"),
        "xpm" => img(ImageKind::Xpm, "X PixMap (XPM)"),
        "icns" => img(ImageKind::Icns, "Apple Icon Image (ICNS)"),
        "cur" => img(ImageKind::Cur, "Windows Cursor (CUR)"),
        "ani" => img(ImageKind::Ani, "Animated Windows Cursor (ANI)"),
        _ => return None,
    };
    Some(res)
}

fn detect_by_magic_bytes(bytes: &[u8], ext: &str) -> Option<FileFormat> {
    if bytes.len() < 4 {
        return None;
    }
    // 3D binary magic headers
    if bytes.starts_with(b"glTF") {
        return Some(model3d(Model3DKind::Glb, "Binary glTF 2.0 Model"));
    }
    if bytes.starts_with(b"Kaydara FBX Binary") {
        return Some(model3d(Model3DKind::Fbx, "Autodesk FBX 3D Scene"));
    }
    if bytes.starts_with(b"BLENDER") {
        return Some(model3d(Model3DKind::Blend, "Blender 3D Project (.blend)"));
    }
    if bytes.starts_with(b"PXR-USDC") {
        return Some(model3d(Model3DKind::Usd, "Universal Scene Description (Crate)"));
    }
    if bytes.starts_with(b"IDP2") && ext == "md2" {
        return Some(model3d(Model3DKind::Md2, "Quake II MD2 Animated Model"));
    }
    if bytes.starts_with(b"IDP3") && ext == "md3" {
        return Some(model3d(Model3DKind::Md3, "Quake III MD3 Model"));
    }
    if bytes.starts_with(b"INTERQUAKEMODEL") {
        return Some(model3d(Model3DKind::Iqm, "Inter-Quake Model (IQM)"));
    }
    if (bytes.starts_with(b"ply\n") || bytes.starts_with(b"ply\r\n")) && (ext.is_empty() || ext == "ply") {
        return Some(model3d(Model3DKind::Ply, "PLY Mesh / Point Cloud / 3DGS"));
    }
    if ext == "spz" && bytes.starts_with(&[0x1F, 0x8B]) {
        return Some(model3d(Model3DKind::Spz, "Compressed Gaussian Splat (.spz)"));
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
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" {
        let form = &bytes[8..12];
        if form == b"WEBP" {
            return Some(img(ImageKind::Webp, "WebP Image"));
        }
        if form == b"ACON" {
            return Some(img(ImageKind::Ani, "Animated Windows Cursor (ANI)"));
        }
        if form.starts_with(b"CDR") || form.starts_with(b"CMX") {
            return Some(img(ImageKind::CorelDraw, "CorelDRAW / CMX Vector"));
        }
    }
    if bytes.starts_with(b"icns") {
        return Some(img(ImageKind::Icns, "Apple Icon Image (ICNS)"));
    }
    if bytes.starts_with(&[0xC5, 0xD0, 0xD3, 0xC6]) || bytes.starts_with(b"%!PS") {
        if ext == "ai" {
            return Some(img(ImageKind::Illustrator, "Adobe Illustrator Artwork"));
        }
        return Some(img(ImageKind::EpsPs, "PostScript / EPS Vector"));
    }
    if bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
        || (bytes.len() >= 44 && bytes[0..4] == [0x01, 0x00, 0x00, 0x00] && &bytes[40..44] == b" EMF")
    {
        return Some(img(ImageKind::Metafile, "Windows Metafile (EMF/WMF)"));
    }
    if bytes.starts_with(&[0x00, 0x00, 0x02, 0x00]) && ext == "cur" {
        return Some(img(ImageKind::Cur, "Windows Cursor (CUR)"));
    }
    if bytes.starts_with(&[0x1F, 0x8B]) && ext == "svgz" {
        return Some(img(ImageKind::Svg, "Compressed SVG (SVGZ)"));
    }
    if bytes.starts_with(b"/* XPM */") {
        return Some(img(ImageKind::Xpm, "X PixMap (XPM)"));
    }
    if bytes.starts_with(b"#FIG") {
        return Some(img(ImageKind::Fig, "Xfig Vector Drawing"));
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
        if ext == "sketch" {
            return Some(img(ImageKind::Sketch, "Sketch Design Document"));
        }
        if ext == "fig" {
            return Some(img(ImageKind::Fig, "Figma Design Document"));
        }
        if ext == "cdr" || ext == "cmx" {
            return Some(img(ImageKind::CorelDraw, "CorelDRAW / CMX Vector"));
        }
        if ext == "usdz" {
            return Some(model3d(Model3DKind::Usdz, "USDZ Universal Scene Archive"));
        }
        if matches!(
            ext,
            "jar" | "war" | "ear" | "apk" | "aab" | "ipa" | "whl" | "egg" | "nupkg" | "msix" | "appx" | "appxbundle" | "rlib"
        ) {
            return Some(binary(BinaryKind::PackageArchive, "Compiled Package Archive"));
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
        return Some(binary(BinaryKind::ElfBinary, "ELF Executable / Object"));
    }
    if bytes.starts_with(b"MZ") && matches!(ext, "exe" | "dll" | "sys" | "ocx" | "scr" | "com" | "pyd" | "cpl" | "drv" | "") {
        return Some(binary(BinaryKind::PeExecutable, "Windows PE Executable / DLL"));
    }
    if bytes.starts_with(b"\0asm") {
        return Some(binary(BinaryKind::Wasm, "WebAssembly Binary (WASM)"));
    }
    if bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) && ext == "class" {
        return Some(binary(BinaryKind::JavaClass, "Java Bytecode (.class)"));
    }
    if bytes.len() >= 4
        && matches!(
            &bytes[0..4],
            [0xFE, 0xED, 0xFA, 0xCE]
                | [0xFE, 0xED, 0xFA, 0xCF]
                | [0xCE, 0xFA, 0xED, 0xFE]
                | [0xCF, 0xFA, 0xED, 0xFE]
                | [0xCA, 0xFE, 0xBA, 0xBF]
        )
    {
        return Some(binary(BinaryKind::MachO, "macOS Mach-O Binary"));
    }
    if bytes.starts_with(b"!<arch>\n") {
        let name = if ext == "deb" { "Debian Package (.deb)" } else { "Static Archive Library" };
        let kind = if ext == "deb" { BinaryKind::PackageArchive } else { BinaryKind::StaticLib };
        return Some(binary(kind, name));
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
        if matches!(ext, "m4a" | "m4b" | "m4p" | "m4r" | "aac") || matches!(brand, b"M4A " | b"M4B ") {
            return Some(audio(AudioKind::M4a, "MPEG-4 Audio (M4A)"));
        }
        if ext == "mov" || brand == b"qt  " {
            return Some(video(VideoKind::Mov, "QuickTime Movie (MOV)"));
        }
        if ext == "3gp" || ext == "3g2" || brand.starts_with(b"3g") {
            return Some(video(VideoKind::ThreeGp, "3GPP Mobile Video"));
        }
        if ext == "m4v" {
            return Some(video(VideoKind::M4v, "MPEG-4 Video (M4V)"));
        }
        return Some(video(VideoKind::Mp4, "MP4 Video"));
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        if ext == "mka" {
            return Some(audio(AudioKind::Mka, "Matroska Audio (MKA)"));
        }
        if ext == "webm" {
            return Some(video(VideoKind::Webm, "WebM Video"));
        }
        return Some(video(VideoKind::Mkv, "Matroska Video (MKV)"));
    }
    if bytes.starts_with(b"fLaC") {
        return Some(audio(AudioKind::Flac, "FLAC Lossless Audio"));
    }
    if bytes.starts_with(b"OggS") {
        if ext == "ogv" {
            return Some(video(VideoKind::Ogv, "Ogg Theora Video"));
        }
        if ext == "opus" {
            return Some(audio(AudioKind::Opus, "Opus Audio"));
        }
        return Some(audio(AudioKind::Ogg, "Ogg Vorbis Audio"));
    }
    if bytes.starts_with(b"ID3") && matches!(ext, "mp3" | "mp2" | "mp1" | "") {
        return Some(audio(AudioKind::Mp3, "MP3 Audio"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" {
        if &bytes[8..12] == b"WAVE" {
            return Some(audio(AudioKind::Wav, "Waveform Audio (WAV)"));
        }
        if &bytes[8..12] == b"AVI " {
            return Some(video(VideoKind::Avi, "AVI Video"));
        }
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"FORM" && (&bytes[8..12] == b"AIFF" || &bytes[8..12] == b"AIFC") {
        return Some(audio(AudioKind::Aiff, "AIFF Audio"));
    }
    if bytes.starts_with(b"FLV") {
        return Some(video(VideoKind::Flv, "Flash Video (FLV)"));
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
        "xml" | "xsl" | "xslt" | "xsd" | "xaml" => "XML",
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
        // Section 9 Programming Languages
        "dart" => "Dart",
        "pl" | "pm" => "Perl",
        "r" => "R",
        "m" | "mlx" => "MATLAB / Objective-C",
        "mm" => "Objective-C++",
        "sc" | "scala" => "Scala",
        "groovy" => "Groovy",
        "clj" | "cljs" => "Clojure",
        "hs" | "lhs" => "Haskell",
        "ml" | "mli" => "OCaml",
        "fs" | "fsi" | "fsx" => "F#",
        "vb" | "vbs" => "Visual Basic",
        "bas" => "BASIC",
        "awk" => "AWK",
        "sed" => "sed",
        "tcl" => "Tcl",
        "v" | "sv" | "vh" => "Verilog / SystemVerilog",
        "vhd" | "vhdl" => "VHDL",
        "asm" | "s" | "inc" => "Assembly",
        "f" | "for" | "f90" | "f95" | "f03" | "f08" => "Fortran",
        "pas" | "pp" => "Pascal",
        "d" => "D",
        "nim" => "Nim",
        "odin" => "Odin",
        "ex" | "exs" => "Elixir",
        "erl" | "hrl" => "Erlang",
        "el" | "lisp" | "lsp" => "Lisp",
        "scm" => "Scheme",
        "rkt" => "Racket",
        "pro" => "Prolog",
        "sol" => "Solidity",
        "move" => "Move",
        "wat" => "WebAssembly Text (WAT)",
        "cshtml" | "razor" => "ASP.NET Razor",
        "resx" => ".NET Resources",
        // Section 11 Web Development & Internet Data
        "vue" => "Vue",
        "svelte" => "Svelte",
        "astro" => "Astro",
        "dtd" => "XML DTD",
        "avsc" => "Avro Schema",
        "thrift" => "Thrift IDL",
        "wsdl" => "WSDL",
        "prisma" => "Prisma Schema",
        "make" => "Makefile",
        "pom" => "Maven POM",
        "lock" => "Lockfile",
        "sum" => "Checksums",
        "manifest" => "Application Manifest",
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

pub fn is_media_extension(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    detect_audio_extension(&ext).is_some() || detect_video_extension(&ext).is_some()
}

fn audio(kind: AudioKind, format_name: &str) -> FileFormat {
    FileFormat::Audio {
        kind,
        format_name: format_name.into(),
    }
}

fn video(kind: VideoKind, format_name: &str) -> FileFormat {
    FileFormat::Video {
        kind,
        format_name: format_name.into(),
    }
}

pub fn detect_audio_extension(ext: &str) -> Option<FileFormat> {
    let (kind, name) = match ext {
        "mp3" | "mp2" | "mp1" => (AudioKind::Mp3, "MP3 Audio"),
        "wav" | "wave" => (AudioKind::Wav, "Waveform Audio (WAV)"),
        "flac" => (AudioKind::Flac, "FLAC Lossless Audio"),
        "ogg" | "oga" | "spx" => (AudioKind::Ogg, "Ogg Vorbis Audio"),
        "opus" => (AudioKind::Opus, "Opus Audio"),
        "m4a" | "m4b" | "m4p" | "m4r" => (AudioKind::M4a, "MPEG-4 Audio (M4A)"),
        "aac" | "adts" => (AudioKind::Aac, "AAC Audio"),
        "wma" => (AudioKind::Wma, "Windows Media Audio (WMA)"),
        "aiff" | "aif" | "aifc" => (AudioKind::Aiff, "AIFF Audio"),
        "alac" => (AudioKind::Alac, "Apple Lossless (ALAC)"),
        "caf" => (AudioKind::Caf, "Core Audio Format (CAF)"),
        "mka" => (AudioKind::Mka, "Matroska Audio (MKA)"),
        "ac3" | "eac3" => (AudioKind::Ac3, "Dolby Digital (AC-3)"),
        "dts" | "dtshd" => (AudioKind::Dts, "DTS Audio"),
        "amr" | "awb" => (AudioKind::Amr, "AMR Speech Audio"),
        "ape" => (AudioKind::Ape, "Monkey's Audio (APE)"),
        "wv" => (AudioKind::WavPack, "WavPack Lossless (WV)"),
        "mid" | "midi" | "kar" => (AudioKind::Midi, "MIDI Sequence"),
        "au" | "snd" | "ra" | "ram" | "tta" | "tak" | "dsf" | "dff" | "mpc" | "ofr" => {
            (AudioKind::OtherAudio, "Audio File")
        }
        _ => return None,
    };
    Some(audio(kind, name))
}

pub fn detect_video_extension(ext: &str) -> Option<FileFormat> {
    let (kind, name) = match ext {
        "mp4" | "mp4v" => (VideoKind::Mp4, "MP4 Video"),
        "mkv" | "mk3d" => (VideoKind::Mkv, "Matroska Video (MKV)"),
        "webm" => (VideoKind::Webm, "WebM Video"),
        "mov" | "qt" => (VideoKind::Mov, "QuickTime Movie (MOV)"),
        "avi" | "divx" => (VideoKind::Avi, "AVI Video"),
        "wmv" | "asf" => (VideoKind::Wmv, "Windows Media Video (WMV)"),
        "flv" | "f4v" => (VideoKind::Flv, "Flash Video (FLV)"),
        "m4v" => (VideoKind::M4v, "MPEG-4 Video (M4V)"),
        "mpg" | "mpeg" | "m2v" | "mpv" | "mpe" => (VideoKind::Mpeg, "MPEG Video"),
        "m2ts" | "mts" => (VideoKind::TransportStream, "MPEG Transport Stream"),
        "3gp" | "3g2" => (VideoKind::ThreeGp, "3GPP Mobile Video"),
        "ogv" | "ogm" => (VideoKind::Ogv, "Ogg Video (OGV)"),
        "vob" | "ifo" => (VideoKind::Vob, "DVD Video Object (VOB)"),
        "rm" | "rmvb" | "mxf" | "roq" | "nsv" | "bik" | "y4m" | "gifv" => {
            (VideoKind::OtherVideo, "Video File")
        }
        _ => return None,
    };
    Some(video(kind, name))
}

fn binary(kind: BinaryKind, format_name: &str) -> FileFormat {
    FileFormat::Binary {
        kind,
        format_name: format_name.into(),
    }
}

pub fn detect_binary_extension(ext: &str) -> Option<FileFormat> {
    let (kind, name) = match ext {
        "exe" => (BinaryKind::PeExecutable, "Windows Executable (EXE)"),
        "com" => (BinaryKind::PeExecutable, "DOS Executable (COM)"),
        "dll" => (BinaryKind::PeExecutable, "Windows Dynamic-Link Library (DLL)"),
        "pyd" => (BinaryKind::PeExecutable, "Python Native Extension (PYD)"),
        "so" => (BinaryKind::ElfBinary, "Unix Shared Object (SO)"),
        "elf" => (BinaryKind::ElfBinary, "ELF Executable"),
        "out" => (BinaryKind::ElfBinary, "Unix Executable Output"),
        "o" => (BinaryKind::ElfBinary, "Compiled Object File"),
        "dylib" => (BinaryKind::MachO, "macOS Dynamic Library (DYLIB)"),
        "wasm" => (BinaryKind::Wasm, "WebAssembly Binary (WASM)"),
        "class" => (BinaryKind::JavaClass, "Java Bytecode (.class)"),
        "pyc" | "pyo" => (BinaryKind::PythonBytecode, "Python Bytecode"),
        "a" | "lib" | "rlib" => (BinaryKind::StaticLib, "Static / Rust Library"),
        "jar" | "war" | "ear" => (BinaryKind::PackageArchive, "Java Archive Package"),
        "apk" | "aab" => (BinaryKind::PackageArchive, "Android Application Package"),
        "ipa" => (BinaryKind::PackageArchive, "iOS Application Archive"),
        "msi" | "msp" => (BinaryKind::PackageArchive, "Windows Installer Package"),
        "msix" | "appx" | "appxbundle" => (BinaryKind::PackageArchive, "Windows App Package"),
        "deb" => (BinaryKind::PackageArchive, "Debian Package (DEB)"),
        "rpm" => (BinaryKind::PackageArchive, "RPM Package"),
        "dmg" | "pkg" => (BinaryKind::PackageArchive, "macOS Installer / Disk Image"),
        "flatpak" | "snap" | "appimage" => (BinaryKind::PackageArchive, "Linux Application Package"),
        "whl" | "egg" => (BinaryKind::PackageArchive, "Python Wheel / Egg Package"),
        "nupkg" => (BinaryKind::PackageArchive, "NuGet Package"),
        "gem" => (BinaryKind::PackageArchive, "Ruby Gem Package"),
        "crate" => (BinaryKind::PackageArchive, "Rust Crate Package"),
        "pdb" | "sym" => (BinaryKind::DebugSymbols, "Debug Symbols Database"),
        "bin" => (BinaryKind::GenericBinary, "Binary Data (BIN)"),
        _ => return None,
    };
    Some(binary(kind, name))
}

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
    // Section 5 & 6 CAD, B-Rep, BIM, CAM & Additive Manufacturing
    Step,
    Iges,
    Brep,
    Dxf,
    Dwg,
    Ifc,
    ThreeMf,
    Amf,
    Off,
    Vrm,
    Gcode,
    OpenScad,
    FreeCad,
    CadNative,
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
            Self::Step => "STEP",
            Self::Iges => "IGES",
            Self::Brep => "BREP",
            Self::Dxf => "DXF",
            Self::Dwg => "DWG",
            Self::Ifc => "IFC",
            Self::ThreeMf => "3MF",
            Self::Amf => "AMF",
            Self::Off => "OFF",
            Self::Vrm => "VRM",
            Self::Gcode => "GCODE",
            Self::OpenScad => "SCAD",
            Self::FreeCad => "FCSTD",
            Self::CadNative => "CAD",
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


/// Section 12: Spreadsheets, Databases & Scientific/ML Data (Phase 9)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataKind {
    Spreadsheet,
    Database,
    MlModel,
    Geospatial,
    Scientific,
}

impl DataKind {
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Spreadsheet => "SHEET",
            Self::Database => "DB",
            Self::MlModel => "ML/DATA",
            Self::Geospatial => "GEO",
            Self::Scientific => "SCI",
        }
    }
}

/// Section 14: Office, Presentations & Publishing (Phase 9)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeKind {
    PowerPoint,
    OdpPresentation,
    WordDoc,
    OdtDoc,
    Epub,
    Xps,
    Idml,
    Publisher,
    Keynote,
}

impl OfficeKind {
    pub fn short_badge(self) -> &'static str {
        match self {
            Self::PowerPoint => "PPTX",
            Self::OdpPresentation => "ODP",
            Self::WordDoc => "DOCX",
            Self::OdtDoc => "ODT",
            Self::Epub => "EPUB",
            Self::Xps => "XPS",
            Self::Idml => "IDML",
            Self::Publisher => "PUB",
            Self::Keynote => "KEY",
        }
    }
}

/// Section 15 & 16 Operating System, Windows, Linux, Firmware & Disk Image formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemKind {
    WindowsSystem,
    DiskImage,
    Firmware,
    LinuxSystem,
    MiscBinary,
}

impl SystemKind {
    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::WindowsSystem => "WIN",
            Self::DiskImage => "DISK",
            Self::Firmware => "FW",
            Self::LinuxSystem => "SYS",
            Self::MiscBinary => "MISC",
        }
    }
}

/// Section 18 Electronics, PCB, Waveform & Embedded Systems formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElectronicsKind {
    Gerber,
    Drill,
    Waveform,
    Firmware,
    PcbCad,
    Spice,
    NetlistBom,
}

impl ElectronicsKind {
    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::Gerber => "GERBER",
            Self::Drill => "DRILL",
            Self::Waveform => "WAVE",
            Self::Firmware => "HEX/UF2",
            Self::PcbCad => "PCB",
            Self::Spice => "SPICE",
            Self::NetlistBom => "NET/BOM",
        }
    }
}

/// Sections 17, 20 & 21 Archives, Compression, Networking, Security, Certificates & Mobile Dev Packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveSecurityKind {
    Archive,
    PacketCapture,
    Torrent,
    CertificateKey,
    VaultEncrypted,
    MobilePkg,
}

impl ArchiveSecurityKind {
    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::Archive => "ARCHIVE",
            Self::PacketCapture => "PCAP",
            Self::Torrent => "TORRENT",
            Self::CertificateKey => "CERT/KEY",
            Self::VaultEncrypted => "VAULT",
            Self::MobilePkg => "MOBILE",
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
    Data {
        kind: DataKind,
        format_name: String,
    },
    Font {
        format_name: String,
    },
    Office {
        kind: OfficeKind,
        format_name: String,
    },
    System {
        kind: SystemKind,
        format_name: String,
    },
    Electronics {
        kind: ElectronicsKind,
        format_name: String,
    },
    ArchiveSecurity {
        kind: ArchiveSecurityKind,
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
            Self::Data { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Font { format_name } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Office { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::System { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::Electronics { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
            Self::ArchiveSecurity { format_name, .. } => format!("{}{}", format_name.to_uppercase(), ext_upper),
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
            Self::Data { kind, .. } => kind.short_badge().to_string(),
            Self::Font { .. } => "FONT".to_string(),
            Self::Office { kind, .. } => kind.short_badge().to_string(),
            Self::System { kind, .. } => kind.short_badge().to_string(),
            Self::Electronics { kind, .. } => kind.short_badge().to_string(),
            Self::ArchiveSecurity { kind, .. } => kind.short_badge().to_string(),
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

    // 3h. Section 12 Spreadsheets, Databases & Scientific/ML Data (Phase 9)
    if let Some(data_fmt) = detect_data_extension(&ext) {
        return data_fmt;
    }

    // 3i. Section 13 Fonts & Typography (Phase 9)
    if let Some(font_fmt) = detect_font_extension(&ext) {
        return font_fmt;
    }

    // 3j. Section 14 Office, Presentations & Publishing (Phase 9)
    if let Some(off_fmt) = detect_office_extension(&ext) {
        return off_fmt;
    }

    // 3k. Section 18 Electronics, PCB, Waveform & Embedded Systems (Phase 10)
    if let Some(elec_fmt) = detect_electronics_extension(&ext) {
        return elec_fmt;
    }

    // 3k2. Sections 17, 20, 21 & 22 Archives, Security, Mobile Dev & Dev Tooling (Phase 11)
    if let Some(as_fmt) = detect_archive_security_mobile_dev(&ext, filename, bytes) {
        return as_fmt;
    }

    // 3l. Sections 15 & 16 Operating System, Windows, Linux, Firmware & Disk Images (Phase 10)
    if let Some(sys_fmt) = detect_system_extension(&ext, filename, bytes) {
        return sys_fmt;
    }

    // 3m. Section 23 Generic & Miscellaneous Files (Phase 10 — smart text vs binary routing)
    if let Some(misc_fmt) = detect_misc_extension(&ext, bytes) {
        return misc_fmt;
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
        // Section 5 & 6 CAD, B-Rep, BIM, CAM & Additive Manufacturing
        "step" | "stp" | "p21" => model3d(Model3DKind::Step, "STEP ISO-10303-21 CAD B-Rep"),
        "iges" | "igs" => model3d(Model3DKind::Iges, "IGES CAD Exchange Model"),
        "brep" | "brp" => model3d(Model3DKind::Brep, "OpenCASCADE Native B-Rep"),
        "dxf" => model3d(Model3DKind::Dxf, "AutoCAD DXF 2D/3D Drawing"),
        "dwg" => model3d(Model3DKind::Dwg, "AutoCAD DWG Drawing"),
        "ifc" => model3d(Model3DKind::Ifc, "IFC BIM Architecture Model"),
        "3mf" => model3d(Model3DKind::ThreeMf, "3D Manufacturing Format (.3MF)"),
        "amf" => model3d(Model3DKind::Amf, "Additive Manufacturing Format (.AMF)"),
        "off" => model3d(Model3DKind::Off, "Object File Format (.OFF)"),
        "vrm" => model3d(Model3DKind::Vrm, "VRM 3D Avatar (glTF 2.0)"),
        "gcode" | "gco" | "nc" | "ngc" | "tap" | "cnc" => {
            model3d(Model3DKind::Gcode, "G-Code / CNC 3D Toolpath")
        }
        "scad" | "csg" => model3d(Model3DKind::OpenScad, "OpenSCAD Parametric CAD"),
        "fcstd" => model3d(Model3DKind::FreeCad, "FreeCAD Project (.FCStd)"),
        "sldprt" | "sldasm" | "slddrw" | "ipt" | "iam" | "catpart" | "catproduct" | "prt"
        | "asm" | "x_t" | "x_b" | "sat" | "sab" | "3dm" | "skp" | "rvt" | "rfa" | "jt"
        | "x" | "b3d" | "pmx" | "pmd" => {
            model3d(Model3DKind::CadNative, "CAD / 3D Engineering Assembly")
        }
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
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) || bytes.starts_with(&[0x50, 0x4B, 0x05, 0x06]) {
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
            "jar" | "war" | "ear" | "apk" | "aab" | "ipa" | "whl" | "egg" | "nupkg" | "msix" | "appx" | "appxbundle" | "apks" | "xapk"
        ) {
            let pkg_name = match ext {
                "jar" | "war" | "ear" => "Java Archive Package (JAR/WAR/EAR)",
                "apk" | "aab" | "apks" | "xapk" => "Android Application Package (APK)",
                "ipa" => "iOS Application Archive (IPA)",
                "whl" | "egg" => "Python Package Archive (WHL/EGG)",
                "nupkg" => "NuGet Package Archive (NUPKG)",
                "msix" | "appx" | "appxbundle" => "Windows App Package (MSIX/APPX)",
                _ => "ZIP-Based Package Archive",
            };
            return Some(archive_sec_fmt(ArchiveSecurityKind::Archive, pkg_name));
        }
        if ext == "rlib" {
            return Some(binary(BinaryKind::PackageArchive, "Rust Compiled Library (RLIB)"));
        }
        match ext {
            "docx" | "docm" | "dotx" | "dotm" => {
                return Some(office(OfficeKind::WordDoc, "Microsoft Word Document (OOXML)"));
            }
            "odt" => return Some(office(OfficeKind::OdtDoc, "OpenDocument Text (ODT)")),
            "xlsx" | "xlsm" | "xltx" | "xltm" => {
                return Some(data(DataKind::Spreadsheet, "Microsoft Excel Workbook (OOXML)"));
            }
            "ods" | "ots" => {
                return Some(data(DataKind::Spreadsheet, "OpenDocument Spreadsheet (ODS)"));
            }
            "numbers" => {
                return Some(data(DataKind::Spreadsheet, "Apple Numbers Spreadsheet"));
            }
            "pptx" | "pptm" | "ppsx" | "potx" => {
                return Some(office(OfficeKind::PowerPoint, "Microsoft PowerPoint Presentation"));
            }
            "odp" | "otp" => {
                return Some(office(OfficeKind::OdpPresentation, "OpenDocument Presentation (ODP)"));
            }
            "key" => return Some(office(OfficeKind::Keynote, "Apple Keynote Presentation")),
            "pages" => return Some(office(OfficeKind::WordDoc, "Apple Pages Document")),
            "epub" => return Some(office(OfficeKind::Epub, "EPUB E-Book")),
            "xps" | "oxps" => return Some(office(OfficeKind::Xps, "OpenXPS Document")),
            "idml" => return Some(office(OfficeKind::Idml, "Adobe InDesign Markup (IDML)")),
            "kmz" => return Some(data(DataKind::Geospatial, "Compressed KML (KMZ)")),
            "npz" => return Some(data(DataKind::MlModel, "NumPy Compressed Archive (NPZ)")),
            "3mf" => return Some(model3d(Model3DKind::ThreeMf, "3D Manufacturing Format (.3MF)")),
            "fcstd" => return Some(model3d(Model3DKind::FreeCad, "FreeCAD Project (.FCStd)")),
            _ => {}
        }
        let name = match ext {
            "cbz" => "Comic Book ZIP Archive (CBZ)",
            "pk3" | "pk4" => "ZIP-Based Game Package (PK3/PK4)",
            "zip" | "" => "ZIP Compressed Archive",
            _ => "ZIP-Compatible Archive",
        };
        return Some(archive_sec_fmt(ArchiveSecurityKind::Archive, name));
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
        return Some(data(DataKind::Database, "SQLite 3 Database"));
    }
    if bytes.starts_with(b"PAR1") {
        return Some(data(DataKind::MlModel, "Apache Parquet Columnar Data"));
    }
    if bytes.starts_with(b"\x89HDF\r\n\x1a\n") {
        return Some(data(DataKind::Scientific, "HDF5 Hierarchical Data"));
    }
    if bytes.starts_with(b"GGUF") {
        return Some(data(DataKind::MlModel, "GGUF Quantized ML Model"));
    }
    if bytes.starts_with(b"\x93NUMPY") {
        return Some(data(DataKind::MlModel, "NumPy Array (.npy)"));
    }
    if bytes.starts_with(b"SIMPLE  =") {
        return Some(data(DataKind::Scientific, "FITS Astronomical Data"));
    }
    if bytes.starts_with(b"wOFF") {
        return Some(font("WOFF 1.0 Web Font"));
    }
    if bytes.starts_with(b"wOF2") {
        return Some(font("WOFF 2.0 Web Font"));
    }
    if bytes.starts_with(b"OTTO") {
        return Some(font("OpenType Font (CFF)"));
    }
    if bytes.starts_with(b"ttcf") {
        return Some(font("TrueType Font Collection"));
    }
    if bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) && matches!(ext, "ttf" | "otf") {
        return Some(font("TrueType Font (TTF)"));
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

pub fn is_image_extension(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    detect_image_extension(&ext).is_some()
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

fn data(kind: DataKind, format_name: &str) -> FileFormat {
    FileFormat::Data {
        kind,
        format_name: format_name.into(),
    }
}

fn font(format_name: &str) -> FileFormat {
    FileFormat::Font {
        format_name: format_name.into(),
    }
}

fn office(kind: OfficeKind, format_name: &str) -> FileFormat {
    FileFormat::Office {
        kind,
        format_name: format_name.into(),
    }
}

pub fn detect_data_extension(ext: &str) -> Option<FileFormat> {
    let (kind, name) = match ext {
        // Spreadsheets & tabular
        "xlsx" => (DataKind::Spreadsheet, "Microsoft Excel Workbook (XLSX)"),
        "xlsm" => (DataKind::Spreadsheet, "Excel Macro-Enabled Workbook (XLSM)"),
        "xltx" | "xltm" => (DataKind::Spreadsheet, "Excel Spreadsheet Template"),
        "xls" => (DataKind::Spreadsheet, "Microsoft Excel Legacy (XLS)"),
        "xlsb" => (DataKind::Spreadsheet, "Excel Binary Workbook (XLSB)"),
        "ods" | "ots" | "fods" => (DataKind::Spreadsheet, "OpenDocument Spreadsheet (ODS)"),
        "csv" => (DataKind::Spreadsheet, "Comma-Separated Values (CSV)"),
        "tsv" => (DataKind::Spreadsheet, "Tab-Separated Values (TSV)"),
        "dif" => (DataKind::Spreadsheet, "Data Interchange Format (DIF)"),
        "slk" => (DataKind::Spreadsheet, "Symbolic Link Spreadsheet (SYLK)"),
        "numbers" => (DataKind::Spreadsheet, "Apple Numbers Spreadsheet"),
        "prn" => (DataKind::Spreadsheet, "Space-Delimited Table (PRN)"),
        // Databases
        "sqlite" | "sqlite3" | "db" | "db3" => (DataKind::Database, "SQLite 3 Database"),
        "mdb" | "accdb" => (DataKind::Database, "Microsoft Access Database"),
        "rdb" => (DataKind::Database, "Redis Snapshot Database (RDB)"),
        "aof" => (DataKind::Database, "Redis Append-Only Log (AOF)"),
        // ML / Columnar / Serialization
        "safetensors" => (DataKind::MlModel, "SafeTensors Model Weights"),
        "gguf" => (DataKind::MlModel, "GGUF Quantized ML Model"),
        "ggml" => (DataKind::MlModel, "GGML Legacy ML Model"),
        "npy" => (DataKind::MlModel, "NumPy Array (.npy)"),
        "npz" => (DataKind::MlModel, "NumPy Compressed Archive (.npz)"),
        "parquet" => (DataKind::MlModel, "Apache Parquet Columnar Data"),
        "arrow" | "feather" => (DataKind::MlModel, "Apache Arrow / Feather Table"),
        "avro" => (DataKind::MlModel, "Apache Avro Data Container"),
        "bson" => (DataKind::MlModel, "Binary JSON (BSON)"),
        "onnx" => (DataKind::MlModel, "ONNX Neural Network Model"),
        "pt" | "pth" => (DataKind::MlModel, "PyTorch Model Checkpoint"),
        "tflite" => (DataKind::MlModel, "TensorFlow Lite Model"),
        "pkl" | "pickle" => (DataKind::MlModel, "Python Pickle Binary"),
        // Scientific & Geospatial
        "h5" | "hdf5" => (DataKind::Scientific, "HDF5 Hierarchical Data"),
        "fits" | "fit" | "fts" => (DataKind::Scientific, "FITS Astronomical Data"),
        "vtk" | "vtu" => (DataKind::Scientific, "VTK Scientific Visualization"),
        "sdf" | "mol" | "cif" => (DataKind::Scientific, "Molecular / Crystallographic Data"),
        "geojson" => (DataKind::Geospatial, "GeoJSON Spatial Data"),
        "gpx" => (DataKind::Geospatial, "GPS Exchange Format (GPX)"),
        "kml" => (DataKind::Geospatial, "Keyhole Markup Language (KML)"),
        "kmz" => (DataKind::Geospatial, "Compressed KML (KMZ)"),
        _ => return None,
    };
    Some(data(kind, name))
}

pub fn detect_font_extension(ext: &str) -> Option<FileFormat> {
    let name = match ext {
        "ttf" => "TrueType Font (TTF)",
        "otf" => "OpenType Font (OTF)",
        "woff" => "Web Open Font Format 1.0 (WOFF)",
        "woff2" => "Web Open Font Format 2.0 (WOFF2)",
        "ttc" | "otc" => "TrueType / OpenType Font Collection",
        "fnt" | "fon" => "Windows Bitmap Font",
        "sfd" => "FontForge Spline Font Database (SFD)",
        "ufo" => "Unified Font Object (UFO)",
        "designspace" => "OpenType Variable Designspace",
        "pfb" | "pfa" => "PostScript Type 1 Font",
        "afm" => "Adobe Font Metrics (AFM)",
        "bdf" => "Glyph Bitmap Distribution Format (BDF)",
        "pcf" => "X11 Portable Compiled Font (PCF)",
        "eot" => "Embedded OpenType Font (EOT)",
        _ => return None,
    };
    Some(font(name))
}

pub fn detect_office_extension(ext: &str) -> Option<FileFormat> {
    let (kind, name) = match ext {
        "pptx" => (OfficeKind::PowerPoint, "Microsoft PowerPoint Presentation (PPTX)"),
        "pptm" => (OfficeKind::PowerPoint, "PowerPoint Macro-Enabled Deck (PPTM)"),
        "ppsx" => (OfficeKind::PowerPoint, "PowerPoint Slide Show (PPSX)"),
        "potx" => (OfficeKind::PowerPoint, "PowerPoint Template (POTX)"),
        "ppt" | "pps" => (OfficeKind::PowerPoint, "Microsoft PowerPoint Legacy (PPT)"),
        "odp" | "otp" => (OfficeKind::OdpPresentation, "OpenDocument Presentation (ODP)"),
        "key" => (OfficeKind::Keynote, "Apple Keynote Presentation"),
        "docx" => (OfficeKind::WordDoc, "Microsoft Word Document (DOCX)"),
        "docm" => (OfficeKind::WordDoc, "Word Macro-Enabled Document (DOCM)"),
        "dotx" | "dotm" => (OfficeKind::WordDoc, "Word Document Template"),
        "doc" => (OfficeKind::WordDoc, "Microsoft Word Legacy (DOC)"),
        "pages" => (OfficeKind::WordDoc, "Apple Pages Document"),
        "wps" => (OfficeKind::WordDoc, "WPS / Microsoft Works Document"),
        "odt" | "fodt" => (OfficeKind::OdtDoc, "OpenDocument Text (ODT)"),
        "epub" => (OfficeKind::Epub, "EPUB E-Book"),
        "xps" | "oxps" => (OfficeKind::Xps, "OpenXPS Document"),
        "idml" | "indd" => (OfficeKind::Idml, "Adobe InDesign Document"),
        "pub" => (OfficeKind::Publisher, "Microsoft Publisher Document"),
        _ => return None,
    };
    Some(office(kind, name))
}


fn system_fmt(kind: SystemKind, format_name: &str) -> FileFormat {
    FileFormat::System {
        kind,
        format_name: format_name.into(),
    }
}

fn electronics_fmt(kind: ElectronicsKind, format_name: &str) -> FileFormat {
    FileFormat::Electronics {
        kind,
        format_name: format_name.into(),
    }
}

/// Section 18: Electronics, PCB, Waveform & Embedded Systems
pub fn detect_electronics_extension(ext: &str) -> Option<FileFormat> {
    let (kind, name) = match ext {
        // Gerber PCB layers
        "gerber" | "gbr" | "gbx" => (ElectronicsKind::Gerber, "Gerber PCB Artwork Layer"),
        "gtl" => (ElectronicsKind::Gerber, "Gerber Top Copper Layer (GTL)"),
        "gbl" => (ElectronicsKind::Gerber, "Gerber Bottom Copper Layer (GBL)"),
        "gts" => (ElectronicsKind::Gerber, "Gerber Top Soldermask (GTS)"),
        "gbs" => (ElectronicsKind::Gerber, "Gerber Bottom Soldermask (GBS)"),
        "gto" => (ElectronicsKind::Gerber, "Gerber Top Silkscreen (GTO)"),
        "gbo" => (ElectronicsKind::Gerber, "Gerber Bottom Silkscreen (GBO)"),
        // Excellon Drill
        "drl" | "xln" => (ElectronicsKind::Drill, "Excellon PCB Drill File"),
        // Digital & Analog Waveforms
        "vcd" => (ElectronicsKind::Waveform, "Value Change Dump Waveform (VCD)"),
        "fst" => (ElectronicsKind::Waveform, "Fast Signal Trace Waveform (FST)"),
        "wlf" => (ElectronicsKind::Waveform, "ModelSim Wave Log File (WLF)"),
        "fsdb" => (ElectronicsKind::Waveform, "Fast Signal Database (FSDB)"),
        "gtkw" => (ElectronicsKind::Waveform, "GTKWave Save Configuration"),
        // Embedded Firmware & EEPROM
        "hex" | "ihx" => (ElectronicsKind::Firmware, "Intel HEX Firmware Image"),
        "uf2" => (ElectronicsKind::Firmware, "USB Flashing Format Firmware (UF2)"),
        "dfu" => (ElectronicsKind::Firmware, "Device Firmware Upgrade Image (DFU)"),
        "eep" | "eeprom" => (ElectronicsKind::Firmware, "EEPROM Memory Image"),
        // KiCad / Eagle / Schematic / PCB CAD
        "kicad_sch" => (ElectronicsKind::PcbCad, "KiCad Schematic"),
        "kicad_pcb" => (ElectronicsKind::PcbCad, "KiCad PCB Layout"),
        "kicad_pro" => (ElectronicsKind::PcbCad, "KiCad Project File"),
        "kicad_mod" | "footprint" => (ElectronicsKind::PcbCad, "KiCad Footprint Module"),
        "kicad_sym" | "sym" => (ElectronicsKind::PcbCad, "KiCad / Schematic Symbol Library"),
        "kicad_wks" => (ElectronicsKind::PcbCad, "KiCad Drawing Sheet"),
        "sch" => (ElectronicsKind::PcbCad, "Electronic Schematic (SCH)"),
        "brd" | "pcb" => (ElectronicsKind::PcbCad, "PCB Board Layout"),
        "ino" | "pde" => (ElectronicsKind::PcbCad, "Arduino / Processing Sketch"),
        // SPICE & Circuit Simulation
        "sp" | "cir" | "ckt" => (ElectronicsKind::Spice, "SPICE Circuit Netlist"),
        "asc" => (ElectronicsKind::Spice, "LTspice Schematic (ASC)"),
        "asy" => (ElectronicsKind::Spice, "LTspice Symbol (ASY)"),
        "plt" => (ElectronicsKind::Spice, "LTspice Plot Settings (PLT)"),
        "model" | "sub" => (ElectronicsKind::Spice, "SPICE Device Model / Subcircuit"),
        // Netlists & BOM
        "bom" => (ElectronicsKind::NetlistBom, "Bill of Materials (BOM)"),
        "net" | "netlist" => (ElectronicsKind::NetlistBom, "Electronic Circuit Netlist"),
        _ => return None,
    };
    Some(electronics_fmt(kind, name))
}

/// Sections 15 & 16: Operating System, Windows, Linux, Unix, Firmware & Disk Images
pub fn detect_system_extension(ext: &str, filename: &str, bytes: &[u8]) -> Option<FileFormat> {
    let fname_low = filename.to_ascii_lowercase();
    if matches!(fname_low.as_str(), ".bashrc" | ".zshrc" | ".profile" | "bashrc" | "zshrc" | "profile") {
        return Some(text(TextKind::SourceCode, "Shell Script"));
    }

    // Text-based OS config / unit / patch / registry files -> Syntax-highlighted Text Viewer
    match ext {
        "inf" | "ini" | "cfg" | "url" | "theme" | "wer" => {
            return Some(text(TextKind::SourceCode, "INI / Config"));
        }
        "reg" => return Some(text(TextKind::SourceCode, "Windows Registry")),
        "service" | "socket" | "timer" | "mount" | "target" | "desktop" => {
            return Some(text(TextKind::SourceCode, "systemd / Desktop Entry"));
        }
        "patch" | "diff" => return Some(text(TextKind::SourceCode, "Diff / Patch")),
        "ovf" => return Some(text(TextKind::SourceCode, "XML")),
        "bashrc" | "zshrc" | "profile" => return Some(text(TextKind::SourceCode, "Shell Script")),
        _ => {}
    }

    // Binary OS, Windows, Linux, Firmware & Disk Image files -> SystemViewerState
    let (kind, name) = match ext {
        // Section 15 Windows System
        "sys" | "drv" => (SystemKind::WindowsSystem, "Windows Kernel / Device Driver"),
        "dat" => {
            if bytes.starts_with(b"regf") {
                (SystemKind::WindowsSystem, "Windows Registry Hive (DAT)")
            } else if looks_like_text(bytes) {
                return Some(text(TextKind::PlainText, "Data Text (DAT)"));
            } else {
                (SystemKind::WindowsSystem, "Binary Data / Registry File (DAT)")
            }
        }
        "msc" => (SystemKind::WindowsSystem, "Microsoft Management Console Snap-in"),
        "cpl" => (SystemKind::WindowsSystem, "Windows Control Panel Applet"),
        "lnk" => (SystemKind::WindowsSystem, "Windows Shell Link Shortcut (LNK)"),
        "cab" => (SystemKind::WindowsSystem, "Microsoft Cabinet Archive (CAB)"),
        "evtx" => (SystemKind::WindowsSystem, "Windows XML Event Log (EVTX)"),
        "etl" => (SystemKind::WindowsSystem, "Windows Event Trace Log (ETL)"),
        "dmp" | "mdmp" => (SystemKind::WindowsSystem, "Windows Crash Minidump"),
        "scr" => (SystemKind::WindowsSystem, "Windows Screen Saver Executable"),
        "pif" => (SystemKind::WindowsSystem, "Program Information File (PIF)"),
        "ocx" => (SystemKind::WindowsSystem, "ActiveX Control Module (OCX)"),
        "mo" => (SystemKind::LinuxSystem, "GNU Gettext Compiled Translation (MO)"),
        "mui" => (SystemKind::WindowsSystem, "Multilingual User Interface Resource (MUI)"),
        "themepack" | "deskthemepack" => (SystemKind::WindowsSystem, "Windows Theme Pack"),
        "cur" | "ani" => (SystemKind::WindowsSystem, "Windows Cursor / Animated Cursor"),
        "bcd" => (SystemKind::WindowsSystem, "Windows Boot Configuration Data (BCD)"),
        // Section 16 Linux, Firmware & Disk Images
        "journal" => (SystemKind::LinuxSystem, "systemd Binary Journal"),
        "ko" => (SystemKind::LinuxSystem, "Linux Kernel Module (KO)"),
        "core" | "crash" => (SystemKind::LinuxSystem, "Process Core / Crash Dump"),
        "swp" | "swo" => (SystemKind::LinuxSystem, "Vim Swap File"),
        "efi" => (SystemKind::Firmware, "UEFI Executable Image (EFI)"),
        "fd" | "rom" | "bios" | "cap" => (SystemKind::Firmware, "System Firmware / BIOS / UEFI Capsule"),
        "wim" | "esd" | "swm" => (SystemKind::DiskImage, "Windows Imaging Format (WIM / ESD)"),
        "iso" => (SystemKind::DiskImage, "ISO 9660 Optical Disc Image"),
        "img" | "raw" => (SystemKind::DiskImage, "Raw Disk / Partition Image"),
        "vhd" | "vhdx" => (SystemKind::DiskImage, "Hyper-V Virtual Hard Disk"),
        "vmdk" => (SystemKind::DiskImage, "VMware Virtual Disk (VMDK)"),
        "vdi" => (SystemKind::DiskImage, "VirtualBox Disk Image (VDI)"),
        "qcow" | "qcow2" => (SystemKind::DiskImage, "QEMU Copy-On-Write Disk (QCOW2)"),
        "ova" => (SystemKind::DiskImage, "Open Virtualization Appliance (OVA)"),
        "gpt" | "mbr" => (SystemKind::DiskImage, "Disk Partition Table (GPT / MBR)"),
        _ => return None,
    };
    Some(system_fmt(kind, name))
}

/// Section 23: Generic & Miscellaneous Files (auto-routes text vs binary cleanly)
pub fn detect_misc_extension(ext: &str, bytes: &[u8]) -> Option<FileFormat> {
    let label = match ext {
        "todo" => "TODO Checklist",
        "test" | "spec" => "Test Specification",
        "report" => "Report Document",
        "trace" | "prof" | "stack" | "symbols" => "Trace / Profile / Stack",
        "coverage" => "Code Coverage Report",
        "template" | "tpl" | "sample" | "example" => "Template / Sample File",
        "workflow" | "automator" | "action" => "Automation Workflow",
        "rej" => "Patch Reject (REJ)",
        "pid" => "Process ID File (PID)",
        "blob" => "Binary Large Object (BLOB)",
        "tmp" | "temp" => "Temporary File",
        "bak" | "backup" | "old" | "orig" => "Backup / Original File",
        "snap" | "snapshot" => "Snapshot File",
        "gcda" | "gcno" => "GCC Coverage Data",
        "fifo" | "pipe" => "Named Pipe / FIFO",
        "symlink" | "link" | "shortcut" => "Link / Shortcut File",
        "addon" | "extension" => "Addon / Extension Package",
        _ => return None,
    };
    if looks_like_text(bytes) {
        Some(text(TextKind::PlainText, label))
    } else {
        Some(system_fmt(SystemKind::MiscBinary, label))
    }
}


fn archive_sec_fmt(kind: ArchiveSecurityKind, format_name: &str) -> FileFormat {
    FileFormat::ArchiveSecurity {
        kind,
        format_name: format_name.into(),
    }
}

/// Sections 17, 20, 21 & 22: Archives, Networking/Security/Certs, Android/Apple Dev & Dev Tooling
pub fn detect_archive_security_mobile_dev(
    ext: &str,
    filename: &str,
    bytes: &[u8],
) -> Option<FileFormat> {
    let fname_low = filename.to_ascii_lowercase();

    // Section 22 exact dotfiles & build filenames -> Syntax-highlighted SourceCode
    if matches!(
        fname_low.as_str(),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitconfig"
            | ".editorconfig" | ".prettierrc" | ".eslintrc" | ".eslintignore"
            | ".npmrc" | ".nvmrc" | ".node-version" | ".vimrc" | "init.lua"
            | "yarn.lock" | "pnpm-lock.yaml" | "cargo.toml" | "package-lock.json"
            | "pom.xml" | "dockerfile" | "makefile" | "cmakelists.txt" | "hosts"
            | ".htaccess" | ".htpasswd"
    ) || fname_low.ends_with(".gradle.kts")
    {
        let lang = if fname_low.ends_with(".json") || fname_low == ".prettierrc" || fname_low == ".eslintrc" {
            "JSON"
        } else if fname_low.ends_with(".yaml") || fname_low.ends_with(".yml") {
            "YAML"
        } else if fname_low.ends_with(".toml") {
            "TOML"
        } else if fname_low.ends_with(".xml") {
            "XML"
        } else if fname_low.ends_with(".lua") {
            "Lua"
        } else if fname_low.ends_with(".kts") {
            "Kotlin"
        } else if fname_low == "dockerfile" {
            "Dockerfile"
        } else if fname_low == "makefile" {
            "Makefile"
        } else if fname_low == "cmakelists.txt" {
            "CMake"
        } else {
            "Config"
        };
        return Some(text(TextKind::SourceCode, lang));
    }

    // Section 22 IDE / Build / Project extensions -> Syntax-highlighted SourceCode
    match ext {
        "sln" | "csproj" | "vcxproj" | "vbproj" | "fsproj" | "props" | "targets" | "config"
        | "project" | "classpath" | "iml" => return Some(text(TextKind::SourceCode, "XML / MSBuild")),
        "code-workspace" | "sublime-project" | "sublime-workspace" | "launch" | "settings" => {
            return Some(text(TextKind::SourceCode, "JSON / Workspace"));
        }
        "gitignore" | "gitattributes" | "gitmodules" | "gitconfig" | "editorconfig"
        | "prettierrc" | "eslintrc" | "eslintignore" | "npmrc" | "nvmrc" | "node-version"
        | "vimrc" => return Some(text(TextKind::SourceCode, "Dev Config")),
        // Section 20 text-based networking / security / checksum / Apple profile configs
        "sha256" | "sha1" | "md5" => return Some(text(TextKind::PlainText, "Checksum Manifest")),
        "ovpn" | "wg" | "htaccess" | "htpasswd" | "zone" | "hosts" => {
            return Some(text(TextKind::SourceCode, "Network / Security Config"));
        }
        "mobileconfig" | "entitlements" => return Some(text(TextKind::SourceCode, "Apple XML Profile")),
        "plist" => {
            if bytes.starts_with(b"bplist00") {
                return Some(archive_sec_fmt(ArchiveSecurityKind::MobilePkg, "Apple Binary Property List (PLIST)"));
            }
            return Some(text(TextKind::SourceCode, "Apple Property List (XML)"));
        }
        // Section 21 text-based Apple / Xcode UI & localization files
        "storyboard" | "xib" | "stringsdict" | "xcodeproj" | "xcworkspace" => {
            return Some(text(TextKind::SourceCode, "Apple Xcode / XML"));
        }
        "strings" => return Some(text(TextKind::SourceCode, "Apple Localization Strings")),
        "command" => return Some(text(TextKind::SourceCode, "macOS Shell Command")),
        // Section 19 text-based Game Dev, Shaders, Godot, Unity, Unreal & Valve formats
        "gdshader" | "shader" | "compute" | "hlsl" | "glsl" | "wgsl" | "vert" | "frag"
        | "geom" | "tesc" | "tese" | "comp" | "fx" | "usf" | "ush" => {
            return Some(text(TextKind::SourceCode, "GPU Shader Source"));
        }
        "tscn" | "tres" | "import" | "godot" | "unity" | "prefab" | "asset" | "meta"
        | "uproject" | "uplugin" | "vmat" | "kv" | "kv3" | "mat" | "material" | "yarn" => {
            return Some(text(TextKind::SourceCode, "Game Engine Scene / Material / Config"));
        }
        "ttml" => return Some(text(TextKind::SourceCode, "Timed Text Markup (TTML)")),
        _ => {}
    }

    // Section 17, 20 & 21 binary / container / security formats -> ArchiveSecurityState
    let (kind, name) = match ext {
        // Section 17 Archives, Compression & Game/App Packages
        "zip" => (ArchiveSecurityKind::Archive, "ZIP Compressed Archive"),
        "rar" => (ArchiveSecurityKind::Archive, "WinRAR Archive (RAR)"),
        "7z" => (ArchiveSecurityKind::Archive, "7-Zip Archive (7Z)"),
        "tar" => (ArchiveSecurityKind::Archive, "TAR Tape Archive"),
        "gz" | "tgz" => (ArchiveSecurityKind::Archive, "GZIP / TAR+GZIP Archive"),
        "bz2" => (ArchiveSecurityKind::Archive, "Bzip2 Compressed Archive"),
        "xz" => (ArchiveSecurityKind::Archive, "XZ / LZMA2 Compressed Archive"),
        "zst" => (ArchiveSecurityKind::Archive, "Zstandard Compressed Archive (ZST)"),
        "lz4" => (ArchiveSecurityKind::Archive, "LZ4 Compressed Stream"),
        "lz" | "lzma" => (ArchiveSecurityKind::Archive, "Lzip / LZMA Compressed Stream"),
        "ar" => (ArchiveSecurityKind::Archive, "Unix Static Archive (AR)"),
        "cpio" => (ArchiveSecurityKind::Archive, "CPIO Archive"),
        "dmg" => (ArchiveSecurityKind::Archive, "macOS Disk Image (DMG)"),
        "pak" => (ArchiveSecurityKind::Archive, "Game / Application Package (PAK)"),
        "pk3" | "pk4" => (ArchiveSecurityKind::Archive, "ZIP-Based Game Package (PK3/PK4)"),
        "wad" => (ArchiveSecurityKind::Archive, "Game Resource Archive (WAD)"),
        "vpk" => (ArchiveSecurityKind::Archive, "Valve Package Archive (VPK)"),
        "bundle" => (ArchiveSecurityKind::Archive, "Asset Bundle Archive"),
        "unitypackage" => (ArchiveSecurityKind::Archive, "Unity Asset Package"),
        "apks" | "xapk" => (ArchiveSecurityKind::Archive, "Android Split/Extended Package (APKS/XAPK)"),
        // Section 20 Networking, Security & Certificates
        "pcap" | "pcapng" => (ArchiveSecurityKind::PacketCapture, "Network Packet Capture (PCAP)"),
        "torrent" => (ArchiveSecurityKind::Torrent, "BitTorrent Metadata File"),
        "pem" | "crt" | "cer" | "cert" | "der" | "csr" | "p12" | "pfx" | "p7b" | "p7c"
        | "p7s" | "p8" | "key" | "pub" | "gpg" | "pgp" | "sig" => (
            ArchiveSecurityKind::CertificateKey,
            "Cryptographic Certificate / Key / Signature",
        ),
        "kdbx" => (ArchiveSecurityKind::VaultEncrypted, "KeePass Password Database (KDBX)"),
        "keychain" | "wallet" | "vault" | "enc" | "encrypted" => (
            ArchiveSecurityKind::VaultEncrypted,
            "Encrypted Vault / Keychain Container",
        ),
        // Section 21 Android & Apple Development Binaries/Packages
        "dex" | "odex" | "vdex" | "art" => (
            ArchiveSecurityKind::MobilePkg,
            "Android Dalvik / ART Executable",
        ),
        "obb" | "aar" => (ArchiveSecurityKind::MobilePkg, "Android Archive / Expansion (AAR/OBB)"),
        "ipsw" => (ArchiveSecurityKind::MobilePkg, "Apple Firmware Restore Image (IPSW)"),
        "car" | "assetcatalog" => (ArchiveSecurityKind::MobilePkg, "Apple Compiled Asset Catalog (CAR)"),
        "framework" | "xcframework" | "app" | "dsym" => (ArchiveSecurityKind::MobilePkg, "Apple App / Framework / dSYM Bundle"),

        // Section 19: Game Development & Modding (Binary Engines, Shaders, Maps, Audio Banks, Saves, Mods)
        "spv" => (ArchiveSecurityKind::Archive, "SPIR-V Compiled Shader Binary"),
        "uasset" | "umap" | "utoc" | "ucas" => (ArchiveSecurityKind::Archive, "Unreal Engine Asset / Map Package"),
        "vtex" | "vmesh" | "tex" | "texture" | "sprite" => (ArchiveSecurityKind::Archive, "Game Engine Texture / Mesh / Sprite Asset"),
        "bsp" | "nav" | "navmesh" => (ArchiveSecurityKind::Archive, "Game Engine BSP Map / NavMesh"),
        "bank" | "fsb" | "wem" | "bnk" => (ArchiveSecurityKind::Archive, "FMOD / Wwise Game Audio Bank"),
        "save" | "sav" | "slot" | "replay" | "demo" | "dem" | "ghost" | "profile" => (
            ArchiveSecurityKind::Archive,
            "Game Save / Replay / Demo Recording",
        ),
        "esp" | "esm" | "esl" => (ArchiveSecurityKind::Archive, "Bethesda Creation Engine Plugin (ESP/ESM/ESL)"),
        "bsa" | "ba2" => (ArchiveSecurityKind::Archive, "Bethesda Game Archive (BSA/BA2)"),
        "asi" | "mod" => (ArchiveSecurityKind::Archive, "Game Mod / ASI Plugin Binary"),
        "res" => (ArchiveSecurityKind::Archive, "Godot / Game Binary Resource"),

        // Remaining Base-Version Container / Project / Binary Formats from Master Spec
        "aep" | "aepx" | "prproj" | "mogrt" | "drp" | "dra" | "fcpxml" | "imovieproj" | "veg" | "kdenlive" | "mlt" | "otio" => (
            ArchiveSecurityKind::Archive,
            "Video Editing / Compositing Project",
        ),
        "braw" | "r3d" | "ari" | "crm" | "dpx" | "cin" | "dv" | "yuv" | "h264" | "h265" | "264" | "265" | "hevc" | "vp9" | "av1" => (
            ArchiveSecurityKind::Archive,
            "Cinema RAW / Broadcast Video Stream",
        ),
        "als" | "alp" | "flp" | "logicx" | "band" | "aup" | "aup3" | "rpp" | "sesx" | "npr" | "cpr" => (
            ArchiveSecurityKind::Archive,
            "DAW Audio Production Project",
        ),
        "vst" | "vst3" | "component" | "aaxplugin" | "sf2" | "sf3" | "sfz" | "fxp" | "fxb" | "preset" | "rex" | "rx2" | "pcm" | "voc" | "3ga" => (
            ArchiveSecurityKind::Archive,
            "Audio Plugin / SoundFont / Sample Asset",
        ),
        "ifczip" | "f3d" | "f3z" | "fcstd1" | "catdrawing" | "easm" | "edrw" | "eprt" | "idw" | "ipn" | "par" | "dws" | "dwt" | "ctb" | "gh" | "3w" | "bgcode" | "gc" | "gx" | "photon" | "pwmo" | "pwmx" | "sl1" | "sl2" | "g3d" => (
            ArchiveSecurityKind::Archive,
            "CAD / BIM / Slicer / 3D Print Package",
        ),
        "las" | "laz" | "e57" | "pcd" | "pts" | "ptx" | "xyz" => (
            ArchiveSecurityKind::Archive,
            "LiDAR / 3D Point Cloud Dataset",
        ),
        "shp" | "shx" | "dbf" | "prj" => (
            ArchiveSecurityKind::Archive,
            "ESRI Shapefile GIS Dataset",
        ),
        "grb" | "grb2" | "grib" | "cdf" | "zarr" | "vti" | "vtp" | "vtr" | "vts" | "unv" | "nas" | "op2" | "inp" | "cas" | "fchk" | "wfn" | "cube" | "qasm" | "qobj" | "qpy" => (
            ArchiveSecurityKind::Archive,
            "Scientific / CFD / FEA / Quantum Dataset",
        ),
        "ckpt" | "checkpoint" | "weights" | "pb" | "joblib" | "rdata" | "rds" => (
            ArchiveSecurityKind::Archive,
            "Machine Learning / R Statistical Model Artifact",
        ),
        "odb" | "mdf" | "ldf" | "ndf" | "ibd" | "frm" | "myd" | "myi" | "db-wal" | "db-shm" | "dump" | "orc" | "idx" | "chk" => (
            ArchiveSecurityKind::Archive,
            "Database Storage / Index / Dump File",
        ),
        "abw" | "qxd" | "qxp" | "vfb" | "vfc" | "fpp" => (
            ArchiveSecurityKind::Archive,
            "Publishing / Font Source / Document Container",
        ),
        _ => return None,
    };
    Some(archive_sec_fmt(kind, name))
}

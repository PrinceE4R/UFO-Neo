use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2,
    Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use std::sync::Arc;

const DISPLAY_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/Syne-Bold.ttf");
const UI_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-Regular.ttf");
const MONO_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/RobotoMono-Regular.ttf");

/// Custom display font family used for "UNIVERSAL FILE OPENER", "OPEN ANYTHING", "SYSTEM", and "METADATA".
pub fn display_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontRole {
    Display,
    Body,
    Coding,
}

#[derive(Debug, Clone)]
pub struct SystemFontEntry {
    pub name: String,
    pub path: std::path::PathBuf,
}

/// Scan standard OS font directories for installed `.ttf` and `.otf` fonts.
pub fn scan_system_fonts() -> Vec<SystemFontEntry> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        dirs.push(std::path::PathBuf::from(r"C:\Windows\Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(std::path::PathBuf::from(local).join("Microsoft").join("Windows").join("Fonts"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(std::path::PathBuf::from("/usr/share/fonts"));
        dirs.push(std::path::PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            let h = std::path::PathBuf::from(home);
            dirs.push(h.join(".local/share/fonts"));
            dirs.push(h.join(".fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(std::path::PathBuf::from("/System/Library/Fonts"));
        dirs.push(std::path::PathBuf::from("/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(std::path::PathBuf::from(home).join("Library/Fonts"));
        }
    }

    let mut out = Vec::new();
    let mut stack = dirs;
    let mut seen_names = std::collections::HashSet::new();
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if stack.len() < 128 {
                    stack.push(p);
                }
                continue;
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext != "ttf" && ext != "otf" {
                continue;
            }
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if stem.is_empty() {
                continue;
            }
            // Clean display name (replace underscores/hyphens with spaces)
            let nice = stem.replace('_', " ").replace('-', " ");
            let key = nice.to_ascii_lowercase();
            if seen_names.insert(key) {
                out.push(SystemFontEntry { name: nice, path: p });
            }
        }
    }
    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

pub fn font_label_for_path(path: Option<&str>, default_label: &str) -> String {
    match path {
        Some(p) if !p.trim().is_empty() => std::path::Path::new(p)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.replace('_', " ").replace('-', " "))
            .unwrap_or_else(|| default_label.to_string()),
        _ => default_label.to_string(),
    }
}

/// Install UFO-Neo fonts + Phosphor icons into the egui context, honoring custom user-selected system fonts.
pub fn setup_fonts(ctx: &egui::Context, cfg: &ThemeConfig) {
    let mut fonts = FontDefinitions::default();

    // 1. Display font (mode-dependent): custom path > drop-in ZenDots > bundled Syne-Bold
    let display_bytes = cfg
        .active_font_path(FontRole::Display)
        .and_then(|p| std::fs::read(p).ok())
        .or_else(|| std::fs::read("assets/fonts/ZenDots-Regular.ttf").ok())
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("assets/fonts/ZenDots-Regular.ttf")))
                .and_then(|p| std::fs::read(p).ok())
        });
    let display_data = match display_bytes {
        Some(b) => Arc::new(FontData::from_owned(b)),
        None => Arc::new(FontData::from_static(DISPLAY_FONT_BYTES)),
    };

    // 2. Body (UI) font (mode-dependent): custom path > bundled SpaceGrotesk
    let body_data = match cfg
        .active_font_path(FontRole::Body)
        .and_then(|p| std::fs::read(p).ok())
    {
        Some(b) => Arc::new(FontData::from_owned(b)),
        None => Arc::new(FontData::from_static(UI_FONT_BYTES)),
    };

    // 3. Coding (Monospace) font (mode-dependent): custom path > bundled RobotoMono
    let mono_data = match cfg
        .active_font_path(FontRole::Coding)
        .and_then(|p| std::fs::read(p).ok())
    {
        Some(b) => Arc::new(FontData::from_owned(b)),
        None => Arc::new(FontData::from_static(MONO_FONT_BYTES)),
    };

    fonts.font_data.insert("ufo_display".to_owned(), display_data);
    fonts.font_data.insert("ufo_ui".to_owned(), body_data);
    fonts.font_data.insert("ufo_mono".to_owned(), mono_data);

    // Register Phosphor Regular icons first so icon glyphs resolve cleanly across proportional/display text
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

    // Put our UI & Mono fonts at highest priority (with Phosphor right behind for icon glyphs)
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "ufo_ui".to_owned());

    {
        let mono_fam = fonts.families.entry(FontFamily::Monospace).or_default();
        mono_fam.insert(0, "ufo_mono".to_owned());
        if !mono_fam.iter().any(|n| n == "phosphor") {
            mono_fam.push("phosphor".to_owned());
        }
    }

    fonts.families.insert(
        FontFamily::Name("display".into()),
        vec![
            "ufo_display".to_owned(),
            "ufo_ui".to_owned(),
            "phosphor".to_owned(),
        ],
    );

    ctx.set_fonts(fonts);
}

/// Default Major (accent/sidebar) and Minor (canvas/background) colors for Dark & Light modes.
pub const DEFAULT_DARK_MAJOR: Color32 = Color32::from_rgb(0xC8, 0xFD, 0x01);
pub const DEFAULT_DARK_MINOR: Color32 = Color32::from_rgb(0x06, 0x06, 0x06);
pub const DEFAULT_LIGHT_MAJOR: Color32 = Color32::from_rgb(0xC8, 0xFD, 0x01);
pub const DEFAULT_LIGHT_MINOR: Color32 = Color32::from_rgb(0xF6, 0xF7, 0xF4);
pub const INK_BLACK: Color32 = Color32::from_rgb(0x09, 0x09, 0x09);

pub const ACCENT_PRESETS: &[(&str, Color32)] = &[
    ("UFO Lime", Color32::from_rgb(0xC8, 0xFD, 0x01)),
    ("Cyber Cyan", Color32::from_rgb(0x00, 0xE5, 0xFF)),
    ("Plasma Orange", Color32::from_rgb(0xFF, 0x6B, 0x00)),
    ("Neon Magenta", Color32::from_rgb(0xFF, 0x2E, 0x93)),
    ("Mint Signal", Color32::from_rgb(0x00, 0xE6, 0x99)),
    ("Solar Gold", Color32::from_rgb(0xFF, 0xD6, 0x0A)),
    ("Ultraviolet", Color32::from_rgb(0x9D, 0x4E, 0xDD)),
    ("Crimson", Color32::from_rgb(0xFF, 0x3B, 0x30)),
];

pub const MINOR_DARK_PRESETS: &[(&str, Color32)] = &[
    ("Obsidian", Color32::from_rgb(0x06, 0x06, 0x06)),
    ("Carbon", Color32::from_rgb(0x11, 0x12, 0x14)),
    ("Midnight", Color32::from_rgb(0x0A, 0x0F, 0x1E)),
    ("Deep Forest", Color32::from_rgb(0x07, 0x13, 0x0E)),
    ("Espresso", Color32::from_rgb(0x14, 0x0E, 0x0C)),
    ("Abyss Purple", Color32::from_rgb(0x10, 0x0A, 0x1A)),
    ("Graphite", Color32::from_rgb(0x1B, 0x1D, 0x21)),
    ("Pure Void", Color32::from_rgb(0x00, 0x00, 0x00)),
];

pub const MINOR_LIGHT_PRESETS: &[(&str, Color32)] = &[
    ("Studio Paper", Color32::from_rgb(0xF6, 0xF7, 0xF4)),
    ("Pure White", Color32::from_rgb(0xFF, 0xFF, 0xFF)),
    ("Warm Sand", Color32::from_rgb(0xF5, 0xEF, 0xE6)),
    ("Cool Mist", Color32::from_rgb(0xED, 0xF2, 0xF7)),
    ("Sage Tint", Color32::from_rgb(0xEE, 0xF4, 0xEE)),
    ("Soft Lilac", Color32::from_rgb(0xF3, 0xF0, 0xF8)),
    ("Newsprint", Color32::from_rgb(0xEC, 0xE9, 0xE1)),
    ("Silver Fog", Color32::from_rgb(0xE6, 0xE8, 0xEC)),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSlot {
    Major,
    Minor,
}

#[derive(Debug, Clone)]
pub struct ThemeConfig {
    pub mode: ThemeMode,
    pub dark_major: Color32,
    pub dark_minor: Color32,
    pub light_major: Color32,
    pub light_minor: Color32,
    pub dark_display_font_path: Option<String>,
    pub dark_body_font_path: Option<String>,
    pub dark_coding_font_path: Option<String>,
    pub light_display_font_path: Option<String>,
    pub light_body_font_path: Option<String>,
    pub light_coding_font_path: Option<String>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            dark_major: DEFAULT_DARK_MAJOR,
            dark_minor: DEFAULT_DARK_MINOR,
            light_major: DEFAULT_LIGHT_MAJOR,
            light_minor: DEFAULT_LIGHT_MINOR,
            dark_display_font_path: None,
            dark_body_font_path: None,
            dark_coding_font_path: None,
            light_display_font_path: None,
            light_body_font_path: None,
            light_coding_font_path: None,
        }
    }
}

impl ThemeConfig {
    /// Platform config file path for persisting Dark/Light mode and custom Major & Minor colors.
    pub fn config_path() -> Option<std::path::PathBuf> {
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = std::env::var_os("APPDATA") {
                return Some(std::path::PathBuf::from(appdata).join("ufo-neo").join("theme.ini"));
            }
        }
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(std::path::PathBuf::from(xdg).join("ufo-neo").join("theme.ini"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Some(
                std::path::PathBuf::from(home)
                    .join(".config")
                    .join("ufo-neo")
                    .join("theme.ini"),
            );
        }
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("ufo-neo-theme.ini")))
    }

    /// Load previously saved theme mode and Major/Minor colors from disk.
    pub fn load_saved() -> Self {
        let mut cfg = Self::default();
        let Some(path) = Self::config_path() else {
            return cfg;
        };
        let Ok(content) = std::fs::read_to_string(&path) else {
            return cfg;
        };
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                match k {
                    "mode" => {
                        if v.eq_ignore_ascii_case("light") {
                            cfg.mode = ThemeMode::Light;
                        } else if v.eq_ignore_ascii_case("dark") {
                            cfg.mode = ThemeMode::Dark;
                        }
                    }
                    "dark_major" | "dark_accent" => {
                        if let Some(c) = parse_hex_color(v) {
                            cfg.dark_major = c;
                        }
                    }
                    "dark_minor" => {
                        if let Some(c) = parse_hex_color(v) {
                            cfg.dark_minor = c;
                        }
                    }
                    "light_major" | "light_accent" => {
                        if let Some(c) = parse_hex_color(v) {
                            cfg.light_major = c;
                        }
                    }
                    "light_minor" => {
                        if let Some(c) = parse_hex_color(v) {
                            cfg.light_minor = c;
                        }
                    }
                    "dark_display_font" => {
                        if !v.is_empty() {
                            cfg.dark_display_font_path = Some(v.to_string());
                        }
                    }
                    "dark_body_font" => {
                        if !v.is_empty() {
                            cfg.dark_body_font_path = Some(v.to_string());
                        }
                    }
                    "dark_coding_font" => {
                        if !v.is_empty() {
                            cfg.dark_coding_font_path = Some(v.to_string());
                        }
                    }
                    "light_display_font" => {
                        if !v.is_empty() {
                            cfg.light_display_font_path = Some(v.to_string());
                        }
                    }
                    "light_body_font" => {
                        if !v.is_empty() {
                            cfg.light_body_font_path = Some(v.to_string());
                        }
                    }
                    "light_coding_font" => {
                        if !v.is_empty() {
                            cfg.light_coding_font_path = Some(v.to_string());
                        }
                    }
                    // Legacy fallback for older theme.ini files
                    "display_font" => {
                        if !v.is_empty() {
                            if cfg.dark_display_font_path.is_none() {
                                cfg.dark_display_font_path = Some(v.to_string());
                            }
                            if cfg.light_display_font_path.is_none() {
                                cfg.light_display_font_path = Some(v.to_string());
                            }
                        }
                    }
                    "body_font" => {
                        if !v.is_empty() {
                            if cfg.dark_body_font_path.is_none() {
                                cfg.dark_body_font_path = Some(v.to_string());
                            }
                            if cfg.light_body_font_path.is_none() {
                                cfg.light_body_font_path = Some(v.to_string());
                            }
                        }
                    }
                    "coding_font" => {
                        if !v.is_empty() {
                            if cfg.dark_coding_font_path.is_none() {
                                cfg.dark_coding_font_path = Some(v.to_string());
                            }
                            if cfg.light_coding_font_path.is_none() {
                                cfg.light_coding_font_path = Some(v.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        cfg
    }

    /// Persist theme mode, Dark/Light Major & Minor colors, and per-mode fonts to disk.
    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mode_str = match self.mode {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        };
        let body = format!(
            "# UFO-Neo Theme Configuration\nmode={}\ndark_major={}\ndark_minor={}\nlight_major={}\nlight_minor={}\ndark_display_font={}\ndark_body_font={}\ndark_coding_font={}\nlight_display_font={}\nlight_body_font={}\nlight_coding_font={}\n",
            mode_str,
            color_to_hex(self.dark_major),
            color_to_hex(self.dark_minor),
            color_to_hex(self.light_major),
            color_to_hex(self.light_minor),
            self.dark_display_font_path.as_deref().unwrap_or(""),
            self.dark_body_font_path.as_deref().unwrap_or(""),
            self.dark_coding_font_path.as_deref().unwrap_or(""),
            self.light_display_font_path.as_deref().unwrap_or(""),
            self.light_body_font_path.as_deref().unwrap_or(""),
            self.light_coding_font_path.as_deref().unwrap_or(""),
        );
        let _ = std::fs::write(&path, body);
    }

    pub fn active_font_path(&self, role: FontRole) -> Option<&str> {
        match (self.mode, role) {
            (ThemeMode::Dark, FontRole::Display) => self.dark_display_font_path.as_deref(),
            (ThemeMode::Dark, FontRole::Body) => self.dark_body_font_path.as_deref(),
            (ThemeMode::Dark, FontRole::Coding) => self.dark_coding_font_path.as_deref(),
            (ThemeMode::Light, FontRole::Display) => self.light_display_font_path.as_deref(),
            (ThemeMode::Light, FontRole::Body) => self.light_body_font_path.as_deref(),
            (ThemeMode::Light, FontRole::Coding) => self.light_coding_font_path.as_deref(),
        }
    }

    pub fn active_font_path_mut(&mut self, role: FontRole) -> &mut Option<String> {
        match (self.mode, role) {
            (ThemeMode::Dark, FontRole::Display) => &mut self.dark_display_font_path,
            (ThemeMode::Dark, FontRole::Body) => &mut self.dark_body_font_path,
            (ThemeMode::Dark, FontRole::Coding) => &mut self.dark_coding_font_path,
            (ThemeMode::Light, FontRole::Display) => &mut self.light_display_font_path,
            (ThemeMode::Light, FontRole::Body) => &mut self.light_body_font_path,
            (ThemeMode::Light, FontRole::Coding) => &mut self.light_coding_font_path,
        }
    }

    pub fn active_major(&self) -> Color32 {
        match self.mode {
            ThemeMode::Dark => self.dark_major,
            ThemeMode::Light => self.light_major,
        }
    }

    pub fn active_minor(&self) -> Color32 {
        match self.mode {
            ThemeMode::Dark => self.dark_minor,
            ThemeMode::Light => self.light_minor,
        }
    }

    pub fn active_slot(&self, slot: ColorSlot) -> Color32 {
        match slot {
            ColorSlot::Major => self.active_major(),
            ColorSlot::Minor => self.active_minor(),
        }
    }

    pub fn active_slot_mut(&mut self, slot: ColorSlot) -> &mut Color32 {
        match (self.mode, slot) {
            (ThemeMode::Dark, ColorSlot::Major) => &mut self.dark_major,
            (ThemeMode::Dark, ColorSlot::Minor) => &mut self.dark_minor,
            (ThemeMode::Light, ColorSlot::Major) => &mut self.light_major,
            (ThemeMode::Light, ColorSlot::Minor) => &mut self.light_minor,
        }
    }

    pub fn active_accent(&self) -> Color32 {
        self.active_major()
    }
}

/// Persisted media preference path (sibling `media.ini` beside `theme.ini`).
fn media_prefs_path() -> Option<std::path::PathBuf> {
    ThemeConfig::config_path().and_then(|p| p.parent().map(|d| d.join("media.ini")))
}

/// Load persisted media loop mode (`"off"`, `"one"`, `"all"`). Defaults to `"one"`.
pub fn load_saved_loop_mode_str() -> String {
    if let Some(path) = media_prefs_path() {
        if let Ok(content) = std::fs::read_to_string(&path) {
            for line in content.lines() {
                let line = line.trim();
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim() == "loop_mode" {
                        let val = v.trim().to_ascii_lowercase();
                        if matches!(val.as_str(), "off" | "one" | "all") {
                            return val;
                        }
                    }
                }
            }
        }
    }
    "one".to_string()
}

/// Save media loop mode preference (`"off"`, `"one"`, `"all"`) across sessions.
pub fn save_loop_mode_str(val: &str) {
    if let Some(path) = media_prefs_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = format!("# UFO-Neo Media Preferences\nloop_mode={}\n", val);
        let _ = std::fs::write(&path, body);
    }
}

fn color_luma(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

fn shift_color(c: Color32, delta: i16) -> Color32 {
    Color32::from_rgb(
        (c.r() as i16 + delta).clamp(0, 255) as u8,
        (c.g() as i16 + delta).clamp(0, 255) as u8,
        (c.b() as i16 + delta).clamp(0, 255) as u8,
    )
}

/// Compute high-contrast ink (black or white) for any chosen color.
pub fn contrast_ink(bg: Color32) -> Color32 {
    if color_luma(bg) > 0.45 {
        INK_BLACK
    } else {
        Color32::from_rgb(0xFA, 0xFA, 0xFA)
    }
}

fn srgb_channel_to_linear(u: u8) -> f32 {
    let v = u as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 relative luminance in [0.0, 1.0].
pub fn relative_luminance(c: Color32) -> f32 {
    0.2126 * srgb_channel_to_linear(c.r())
        + 0.7152 * srgb_channel_to_linear(c.g())
        + 0.0722 * srgb_channel_to_linear(c.b())
}

/// WCAG 2.1 contrast ratio in [1.0, 21.0].
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Ensure an accent color used for logos, titles, and foreground text always maintains
/// strong contrast (>= 4.5:1) against `bg` in both Dark Mode (dark primary on dark canvas)
/// and Light Mode (light primary on light canvas).
pub fn readable_accent_on_bg(accent: Color32, bg: Color32, is_dark_bg: bool) -> Color32 {
    if contrast_ratio(accent, bg) >= 4.2 {
        return accent;
    }
    let target = if is_dark_bg {
        Color32::from_rgb(0xF4, 0xF5, 0xF7)
    } else {
        INK_BLACK
    };
    let mut best = target;
    for step in 1..=20 {
        let t = step as f32 / 20.0;
        let cand = lerp_color32(accent, target, t);
        if contrast_ratio(cand, bg) >= 4.8 {
            best = cand;
            break;
        }
    }
    best
}

/// Darken a bright accent slightly when used as text on a light canvas.
pub fn readable_accent_on_light(c: Color32) -> Color32 {
    readable_accent_on_bg(c, Color32::from_rgb(0xF6, 0xF7, 0xF4), false)
}

pub fn color_to_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

pub fn parse_hex_color(s: &str) -> Option<Color32> {
    let clean = s.trim().trim_start_matches('#');
    if clean.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub bg_canvas: Color32,
    pub bg_surface: Color32,
    pub bg_surface_alt: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub on_accent: Color32,
    pub sidebar_bg: Color32,
    pub sidebar_fg: Color32,
    pub sidebar_muted: Color32,
    pub sidebar_rule: Color32,
    pub sidebar_subrule: Color32,
    pub code_bg: Color32,
    pub syntax_keyword: Color32,
    pub syntax_string: Color32,
    pub syntax_comment: Color32,
    pub syntax_number: Color32,
    pub syntax_type: Color32,
    pub status_error: Color32,
    pub status_warn: Color32,
    pub status_info: Color32,
    pub status_ok: Color32,
}

impl Palette {
    pub fn from_config(cfg: &ThemeConfig) -> Self {
        let accent = cfg.active_major();
        let minor = cfg.active_minor();
        let on_accent = contrast_ink(accent);
        let sidebar_muted = if on_accent == INK_BLACK {
            Color32::from_rgba_unmultiplied(0x10, 0x10, 0x10, 175)
        } else {
            Color32::from_rgba_unmultiplied(0xF0, 0xF0, 0xF0, 185)
        };
        let sidebar_rule = if on_accent == INK_BLACK {
            Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 220)
        } else {
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 200)
        };
        let sidebar_subrule = if on_accent == INK_BLACK {
            Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 95)
        } else {
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 90)
        };

        let minor_is_dark = color_luma(minor) < 0.48;

        if minor_is_dark {
            let bg_surface = shift_color(minor, 12);
            let accent_text = readable_accent_on_bg(accent, bg_surface, true);
            Self {
                is_dark: true,
                bg_canvas: minor,
                bg_surface,
                bg_surface_alt: shift_color(minor, 21),
                border_subtle: shift_color(minor, 34),
                border_strong: shift_color(minor, 62),
                text_primary: Color32::from_rgb(0xF2, 0xF2, 0xF2),
                text_secondary: Color32::from_rgb(0xB8, 0xB8, 0xB8),
                text_muted: Color32::from_rgb(0x74, 0x74, 0x74),
                accent,
                accent_text,
                on_accent,
                sidebar_bg: accent,
                sidebar_fg: on_accent,
                sidebar_muted,
                sidebar_rule,
                sidebar_subrule,
                code_bg: shift_color(minor, 8),
                syntax_keyword: accent_text,
                syntax_string: Color32::from_rgb(0xA6, 0xE2, 0x2E),
                syntax_comment: Color32::from_rgb(0x6E, 0x76, 0x81),
                syntax_number: Color32::from_rgb(0xFF, 0xB8, 0x6C),
                syntax_type: Color32::from_rgb(0x79, 0xDC, 0xEE),
                status_error: Color32::from_rgb(0xFF, 0x55, 0x55),
                status_warn: Color32::from_rgb(0xFF, 0xC1, 0x07),
                status_info: Color32::from_rgb(0x64, 0xD2, 0xFF),
                status_ok: accent_text,
            }
        } else {
            let bg_surface = shift_color(minor, 10);
            let accent_text = readable_accent_on_bg(accent, bg_surface, false);
            Self {
                is_dark: false,
                bg_canvas: minor,
                bg_surface: shift_color(minor, 10),
                bg_surface_alt: shift_color(minor, -12),
                border_subtle: shift_color(minor, -34),
                border_strong: shift_color(minor, -88),
                text_primary: Color32::from_rgb(0x11, 0x12, 0x10),
                text_secondary: Color32::from_rgb(0x45, 0x4A, 0x40),
                text_muted: Color32::from_rgb(0x78, 0x80, 0x72),
                accent,
                accent_text,
                on_accent,
                sidebar_bg: accent,
                sidebar_fg: on_accent,
                sidebar_muted,
                sidebar_rule,
                sidebar_subrule,
                code_bg: shift_color(minor, -9),
                syntax_keyword: accent_text,
                syntax_string: Color32::from_rgb(0x1E, 0x7A, 0x3C),
                syntax_comment: Color32::from_rgb(0x78, 0x80, 0x72),
                syntax_number: Color32::from_rgb(0xB8, 0x5B, 0x00),
                syntax_type: Color32::from_rgb(0x00, 0x64, 0x94),
                status_error: Color32::from_rgb(0xD3, 0x2F, 0x2F),
                status_warn: Color32::from_rgb(0xB2, 0x6A, 0x00),
                status_info: Color32::from_rgb(0x02, 0x77, 0xBD),
                status_ok: accent_text,
            }
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, cfg: &ThemeConfig) {
    let p = Palette::from_config(cfg);
    let mut visuals = match cfg.mode {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };

    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_surface;
    visuals.extreme_bg_color = p.code_bg;
    visuals.faint_bg_color = p.bg_surface_alt;
    visuals.override_text_color = Some(p.text_primary);
    visuals.selection.bg_fill = p.accent.gamma_multiply(0.32);
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.bg_surface;
    visuals.widgets.inactive.weak_bg_fill = p.bg_surface;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(16);

    visuals.widgets.hovered.bg_fill = p.bg_surface_alt;
    visuals.widgets.hovered.weak_bg_fill = p.bg_surface_alt;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(16);

    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.weak_bg_fill = p.accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.on_accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(16);

    visuals.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.window_corner_radius = CornerRadius::same(10);

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.window_margin = Margin::same(12);
    ctx.set_style(style);
}

/// Draw a sleek pill button (solid accent when active, outlined dark/surface when inactive).
pub fn pill_button(ui: &mut Ui, text: &str, active: bool, p: &Palette) -> Response {
    let (fill, fg, stroke) = if active {
        let active_border = if contrast_ratio(p.accent, p.bg_canvas) < 1.8 {
            p.border_strong
        } else {
            p.accent
        };
        (p.accent, p.on_accent, Stroke::new(1.0_f32, active_border))
    } else {
        (p.bg_surface, p.text_primary, Stroke::new(1.0_f32, p.border_strong))
    };

    let btn = egui::Button::new(
        egui::RichText::new(text)
            .color(fg)
            .size(11.5)
            .strong(),
    )
    .fill(fill)
    .stroke(stroke)
    .corner_radius(CornerRadius::same(16))
    .min_size(Vec2::new(0.0, 28.0));

    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Draw an inline pill toggle switch.
pub fn pill_toggle(ui: &mut Ui, label: &str, on: &mut bool, p: &Palette) -> Response {
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(11.0), p.text_primary)
        .size()
        .x;
    let desired = Vec2::new((text_w + 42.0).max(84.0), 26.0);
    let (rect, mut response) = ui.allocate_exact_size(desired, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    let raw_t = ui.ctx().animate_bool_with_time(response.id, *on, 0.16);
    let t = raw_t * raw_t * (3.0 - 2.0 * raw_t);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = (rect.height() * 0.5) as u8;
        let bg = lerp_color32(p.bg_surface, p.accent, t);
        let fg = lerp_color32(p.text_secondary, p.on_accent, t);
        let knob_col = lerp_color32(p.text_muted, p.on_accent, t);
        let border = lerp_color32(p.border_strong, p.accent, t);

        painter.rect(
            rect,
            CornerRadius::same(radius),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let knob_r = rect.height() * 0.34;
        let left_x = rect.left() + rect.height() * 0.5;
        let right_x = rect.right() - rect.height() * 0.5;
        let knob_x = left_x + (right_x - left_x) * t;
        painter.circle_filled(Pos2::new(knob_x, rect.center().y), knob_r, knob_col);

        let text_x_off = rect.left() + rect.height() + 4.0;
        let text_x_on = rect.left() + 10.0;
        let text_x = text_x_off + (text_x_on - text_x_off) * t;
        painter.text(
            Pos2::new(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(11.0),
            fg,
        );
    }

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}


fn lerp_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t).round() as u8,
    )
}

/// Draw a small status/metadata badge pill.
pub fn badge_pill(ui: &mut Ui, text: &str, p: &Palette) {
    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0_f32, p.border_strong))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .size(11.0)
                    .color(p.text_secondary)
                    .monospace(),
            );
        });
}

/// Draw a subtle chamfered-corner outline around a rect (for sidebar status/minimap card).
pub fn paint_chamfered_frame(painter: &egui::Painter, rect: Rect, cut: f32, fill: Color32, stroke: Stroke) {
    let pts = vec![
        Pos2::new(rect.left() + cut, rect.top()),
        Pos2::new(rect.right(), rect.top()),
        Pos2::new(rect.right(), rect.bottom() - cut),
        Pos2::new(rect.right() - cut, rect.bottom()),
        Pos2::new(rect.left(), rect.bottom()),
        Pos2::new(rect.left(), rect.top() + cut),
    ];
    painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
}

/// Render native-working window controls ALWAYS ordered left-to-right: Minimize, Maximize/Restore, Close.
pub fn render_window_controls(ui: &mut Ui, fg: Color32, hover_bg: Color32) {
    let ctx = ui.ctx().clone();
    let (is_maximized, is_fullscreen) = ctx.input(|i| {
        (
            i.viewport().maximized.unwrap_or(false),
            i.viewport().fullscreen.unwrap_or(false),
        )
    });

    // Allocate a fixed box so even inside a right_to_left parent, buttons stay strictly [ - ][ □ ][ × ].
    ui.allocate_ui(Vec2::new(92.0, 24.0), |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            let win_btn = |ui: &mut Ui, icon: &str, tip: &str, close_hover: bool| -> bool {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 24.0), Sense::click());
                if resp.hovered() {
                    let bg = if close_hover {
                        Color32::from_rgb(0xE8, 0x11, 0x23)
                    } else {
                        hover_bg
                    };
                    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
                }
                let icon_col = if resp.hovered() && close_hover {
                    Color32::WHITE
                } else {
                    fg
                };
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(15.0),
                    icon_col,
                );
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                crate::spring::track_tooltip(&resp, &tip.to_uppercase());
                resp.clicked()
            };

            // 1. Minimize (left)
            if win_btn(ui, egui_phosphor::regular::MINUS, "Minimize", false) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }

            // 2. Maximize / Restore (middle) — exits fullscreen cleanly if fullscreen is active
            let max_icon = if is_maximized || is_fullscreen {
                egui_phosphor::regular::CORNERS_IN
            } else {
                egui_phosphor::regular::SQUARE
            };
            let max_tip = if is_fullscreen {
                "Exit Fullscreen"
            } else if is_maximized {
                "Restore"
            } else {
                "Maximize"
            };
            if win_btn(ui, max_icon, max_tip, false) {
                if is_fullscreen {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                }
            }

            // 3. Close (far right)
            if win_btn(ui, egui_phosphor::regular::X, "Close", true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    });
}

/// Clean, generously padded single-line text input with rounded corners and accent focus ring.
pub fn styled_text_input(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    monospace: bool,
    p: &Palette,
) -> egui::Response {
    let mut inner_resp: Option<egui::Response> = None;
    let frame_resp = egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0_f32, p.border_strong))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            let mut te = egui::TextEdit::singleline(value)
                .frame(false)
                .hint_text(egui::RichText::new(hint).color(p.text_muted))
                .vertical_align(egui::Align::Center)
                .desired_width((width - 24.0).max(40.0));
            if monospace {
                te = te.font(egui::TextStyle::Monospace);
            }
            inner_resp = Some(ui.add(te));
        });

    let resp = inner_resp.unwrap();
    if resp.has_focus() {
        ui.painter().rect_stroke(
            frame_resp.response.rect,
            CornerRadius::same(10),
            Stroke::new(1.5_f32, p.accent),
            StrokeKind::Inside,
        );
    }
    resp
}

/// Paint a sleek recessed track with a morphing 2D stadium/capsule thumb:
/// - Resting: vertical hollow capsule (8x16) with crisp thick border.
/// - Hovered / Dragged: smoothly expands horizontally into a wide horizontal stadium (24x15).
/// - Clamped strictly inside `[track_rect.left() + half_w, track_rect.right() - half_w]` so it
///   never overflows past the left or right edge of the bar, and fill stops cleanly at the left edge.
pub fn paint_morphing_stadium_bar(
    ui: &Ui,
    id: egui::Id,
    track_rect: Rect,
    frac: f32,
    active_hover: bool,
    fill_color: Color32,
    border_color: Color32,
    interior_color: Color32,
    groove_bg: Color32,
    groove_border: Color32,
    compact: bool,
) {
    let frac = frac.clamp(0.0, 1.0);
    let expand = ui.ctx().animate_bool_with_time(id, active_hover, 0.14);

    let (rest_w, exp_w, rest_h, exp_h, track_h) = if compact {
        (7.0_f32, 18.0_f32, 14.0_f32, 13.0_f32, 5.0_f32)
    } else {
        (8.0_f32, 24.0_f32, 16.0_f32, 15.0_f32, 5.5_f32)
    };
    let thumb_w = rest_w + (exp_w - rest_w) * expand;
    let thumb_h = rest_h + (exp_h - rest_h) * expand;
    let half_w = thumb_w * 0.5;
    let half_h = thumb_h * 0.5;
    let stroke_w = 2.0 + 0.5 * expand;

    let cy = track_rect.center().y;
    let min_x = track_rect.left() + half_w + 1.0;
    let max_x = (track_rect.right() - half_w - 1.0).max(min_x);
    let thumb_x = min_x + (max_x - min_x) * frac;

    let painter = ui.painter();

    // Recessed background groove
    let groove_rect = Rect::from_min_max(
        Pos2::new(track_rect.left(), cy - track_h * 0.5),
        Pos2::new(track_rect.right(), cy + track_h * 0.5),
    );
    painter.rect(
        groove_rect,
        CornerRadius::same((track_h * 0.5).ceil() as u8),
        groove_bg,
        Stroke::new(1.0_f32, groove_border),
        StrokeKind::Inside,
    );

    // Filled progress stops cleanly at the left edge of the hollow stadium thumb (zero bleed!)
    let fill_right = (thumb_x - half_w + 1.0).clamp(track_rect.left(), track_rect.right());
    if fill_right > track_rect.left() + 0.5 {
        let fill_rect = Rect::from_min_max(
            Pos2::new(track_rect.left(), cy - track_h * 0.5),
            Pos2::new(fill_right, cy + track_h * 0.5),
        );
        painter.rect_filled(
            fill_rect,
            CornerRadius::same((track_h * 0.5).ceil() as u8),
            fill_color,
        );
    }

    // Morphing 2D hollow stadium/capsule thumb
    let thumb_rect = Rect::from_center_size(Pos2::new(thumb_x, cy), Vec2::new(thumb_w, thumb_h));
    let thumb_rad = (half_w.min(half_h)).round().clamp(3.0, 12.0) as u8;
    painter.rect(
        thumb_rect,
        CornerRadius::same(thumb_rad),
        interior_color,
        Stroke::new(stroke_w, border_color),
        StrokeKind::Inside,
    );
}

/// Unified full-pill search bar used across the entire app (sidebar folder search, font picker,
/// binary strings/package/hex filter, HAR filter, text find, spreadsheet filter).
pub fn pill_search_bar(
    ui: &mut Ui,
    query: &mut String,
    hint: &str,
    width: f32,
    on_sidebar: bool,
    p: &Palette,
) -> Response {
    let (bg, fg, hint_col, border_idle, border_focus) = if on_sidebar {
        (
            Color32::from_rgba_unmultiplied(0x09, 0x09, 0x09, 235),
            Color32::from_rgb(0xF5, 0xF5, 0xF5),
            Color32::from_rgb(0x9A, 0x9A, 0x9A),
            p.sidebar_fg,
            p.sidebar_fg,
        )
    } else {
        (
            p.bg_canvas,
            p.text_primary,
            p.text_muted,
            p.border_subtle,
            p.accent,
        )
    };

    let id = ui.make_persistent_id(("ufo_pill_search", hint));
    let is_focused = ui.ctx().memory(|m| m.has_focus(id));

    let mut inner_resp: Option<Response> = None;
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(if is_focused { 1.5_f32 } else { 1.0_f32 }, if is_focused { border_focus } else { border_idle }))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin {
            left: 11,
            right: 8,
            top: 4,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.set_width((width - 19.0).max(60.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::MAGNIFYING_GLASS)
                        .size(12.0)
                        .color(if is_focused { p.accent } else { hint_col }),
                );
                let clear_w = if query.is_empty() { 0.0 } else { 18.0 };
                let edit_w = (ui.available_width() - clear_w).max(40.0);
                let te = egui::TextEdit::singleline(query)
                    .id(id)
                    .frame(false)
                    .desired_width(edit_w)
                    .text_color(fg)
                    .hint_text(egui::RichText::new(hint).size(11.0).color(hint_col))
                    .font(FontId::monospace(11.0));
                let r = ui.add(te);
                inner_resp = Some(r);

                if !query.is_empty() {
                    let clr = ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(egui_phosphor::regular::X)
                                    .size(10.5)
                                    .color(hint_col),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if clr.clicked() {
                        query.clear();
                    }
                }
            });
        });

    inner_resp.unwrap_or_else(|| ui.allocate_response(Vec2::ZERO, Sense::hover()))
}

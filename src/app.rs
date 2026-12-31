use crate::detector::{detect_format, FileFormat};
use crate::encoding::decode_bytes;
use crate::image_cache::ImageCache;
use crate::metadata::FileMetadata;
use crate::spring::{
    begin_tooltip_frame, render_cursor_tooltip, track_tooltip, CursorTooltipState, SpringF32,
};
use crate::theme::{
    apply_theme, color_to_hex, setup_fonts, ColorSlot, Palette, ThemeConfig, ThemeMode,
};
use crate::ui::landing::render_landing;
use crate::ui::sidebar::{render_chamfered_toggle_tab, render_sidebar};
use crate::ui::topbar::{
    render_audio_bottom_bar, render_bottom_bar, render_clock_calendar_window,
    render_color_picker_window,
    render_image_bottom_bar, render_model3d_bottom_bar, render_pdf_bottom_bar, render_spreadsheet_bottom_bar, render_topbar,
    render_video_bottom_bar, TabDescriptor,
};
use crate::viewers::audio_viewer::{render_audio_viewer, AudioPlayer};
use crate::viewers::video_viewer::{render_video_viewer, VideoPlayer, VideoScaleMode};
use crate::viewers::image_decode::{decode_image_file, save_image_to_path, LoadedImage};
use crate::viewers::image_viewer::{render_image_viewer, ImageScaleMode, ImageViewOptions};
use crate::viewers::model3d_decode::{decode_model3d_file, LoadedModel3D};
use crate::viewers::model3d_viewer::{render_model3d_viewer, Model3DViewOptions};
use crate::viewers::pdf_viewer::{render_pdf_viewer, LoadedPdf, PdfScaleMode, PdfViewOptions};
use crate::viewers::binary_viewer::{render_binary_viewer, BinaryViewerState};
use crate::viewers::data_viewer::{render_data_viewer, DataViewerState};
use crate::viewers::electronics_viewer::{render_electronics_viewer, ElectronicsViewerState};
use crate::viewers::archive_security_viewer::{render_archive_security_viewer, ArchiveSecurityState};
use crate::viewers::system_viewer::{render_system_viewer, SystemViewerState};
use crate::viewers::font_viewer::{render_font_viewer, FontViewerState};
use crate::viewers::office_viewer::{render_office_viewer, OfficeViewerState};
use crate::viewers::render_document_body;
use crate::viewers::text_common::TextViewOptions;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Margin, Pos2, Rect, ResizeDirection, Sense,
    Stroke, StrokeKind, TextureHandle, Vec2,
};
use std::path::{Path, PathBuf};

const LOGO_PNG: &[u8] = include_bytes!("../assets/Logo.png");
const SIDEBAR_WIDTH: f32 = 310.0;

pub struct OpenTab {
    pub metadata: FileMetadata,
    pub format: FileFormat,
    pub text_content: Option<String>,
    pub lines: Vec<String>,
    pub options: TextViewOptions,
    pub image_data: Option<LoadedImage>,
    pub image_options: ImageViewOptions,
    pub image_tex_2d: Option<TextureHandle>,
    pub image_tex_3d: Option<TextureHandle>,
    pub pdf_data: Option<LoadedPdf>,
    pub pdf_options: PdfViewOptions,
    pub pdf_tex: Option<TextureHandle>,
    pub model3d_data: Option<LoadedModel3D>,
    pub model3d_loading: Option<std::sync::mpsc::Receiver<Result<LoadedModel3D, String>>>,
    pub model3d_options: Model3DViewOptions,
    pub model3d_tex: Option<TextureHandle>,
    pub audio_player: Option<AudioPlayer>,
    pub video_player: Option<VideoPlayer>,
    pub binary_state: Option<BinaryViewerState>,
    pub data_state: Option<DataViewerState>,
    pub system_state: Option<SystemViewerState>,
    pub electronics_state: Option<ElectronicsViewerState>,
    pub archive_sec_state: Option<ArchiveSecurityState>,
    pub font_state: Option<FontViewerState>,
    pub office_state: Option<OfficeViewerState>,
    pub notebook_textures: std::collections::HashMap<String, TextureHandle>,
    pub sidebar_thumb_tex: Option<TextureHandle>,
    pub sidebar_thumb_rx: Option<std::sync::mpsc::Receiver<Option<(u32, Vec<u8>)>>>,
}

pub struct UfoApp {
    tabs: Vec<OpenTab>,
    active_tab: Option<usize>,
    split_group: Vec<usize>,
    split_weights: Vec<f32>,
    recent_files: Vec<PathBuf>,
    instance_server: crate::ipc::InstanceServer,
    os_reg_status: Option<String>,
    os_thumbs_enabled: bool,
    os_thumb_warning_open: bool,
    close_confirm_open: bool,
    force_close_confirmed: bool,
    theme_cfg: ThemeConfig,
    color_slot: ColorSlot,
    color_picker_open: bool,
    clock_calendar_open: bool,
    cal_year: i32,
    cal_month: u32,
    clock_24h: bool,
    hex_input: String,
    system_fonts: Vec<crate::theme::SystemFontEntry>,
    system_fonts_scanned: bool,
    active_font_role: crate::theme::FontRole,
    font_search: String,
    sidebar_open: bool,
    sidebar_width_spring: SpringF32,
    sidebar_width: f32,
    sidebar_resizing: bool,
    paste_mode: bool,
    paste_input: String,
    search_open: bool,
    focus_search: bool,
    error_banner: Option<String>,
    copied_feedback: f32,
    saved_feedback: f32,
    logo_texture: Option<TextureHandle>,
    image_cache: ImageCache,
    theme_dirty: bool,
    was_maximized_before_fs: bool,
    pending_fs_enter: u8,
    pending_max_restore: u8,
    fs_exit_revealed: bool,
    fs_hud_t: f32,
    fs_hud_spring: SpringF32,
    tooltip_state: CursorTooltipState,
    wgpu_state: Option<eframe::egui_wgpu::RenderState>,
}

impl UfoApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial_files: Vec<crate::ipc::OpenRequest>,
        instance_server: crate::ipc::InstanceServer,
    ) -> Self {
        let theme_cfg = ThemeConfig::load_saved();
        setup_fonts(&cc.egui_ctx, &theme_cfg);
        let logo_texture = load_logo_texture(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, &theme_cfg);

        let mut app = Self {
            tabs: Vec::new(),
            active_tab: None,
            split_group: Vec::new(),
            split_weights: Vec::new(),
            recent_files: Vec::new(),
            instance_server,
            os_reg_status: None,
            os_thumbs_enabled: crate::os_integration::is_os_thumbnails_enabled(),
            os_thumb_warning_open: false,
            close_confirm_open: false,
            force_close_confirmed: false,
            hex_input: color_to_hex(theme_cfg.active_major()),
            theme_cfg,
            color_slot: ColorSlot::Major,
            color_picker_open: false,
            clock_calendar_open: false,
            cal_year: chrono::Datelike::year(&chrono::Local::now()),
            cal_month: chrono::Datelike::month(&chrono::Local::now()),
            clock_24h: false,
            system_fonts: Vec::new(),
            system_fonts_scanned: false,
            active_font_role: crate::theme::FontRole::Display,
            font_search: String::new(),
            sidebar_open: true,
            sidebar_width_spring: SpringF32::snappy(SIDEBAR_WIDTH),
            sidebar_width: SIDEBAR_WIDTH,
            sidebar_resizing: false,
            paste_mode: false,
            paste_input: String::new(),
            search_open: false,
            focus_search: false,
            error_banner: None,
            copied_feedback: 0.0,
            saved_feedback: 0.0,
            logo_texture,
            image_cache: ImageCache::default(),
            theme_dirty: false,
            was_maximized_before_fs: false,
            pending_fs_enter: 0,
            pending_max_restore: 0,
            fs_exit_revealed: false,
            fs_hud_t: 0.0,
            fs_hud_spring: SpringF32::lively(0.0),
            tooltip_state: CursorTooltipState::default(),
            wgpu_state: cc.wgpu_render_state.clone(),
        };

        for req in initial_files {
            app.open_request(req);
        }

        app
    }

    pub fn open_file(&mut self, path: &Path) {
        self.open_file_with_state(path, None, false);
    }

    pub fn open_request(&mut self, req: crate::ipc::OpenRequest) {
        self.open_file_with_state(&req.path, req.seek_secs, req.start_paused);
    }

    fn spawn_sidebar_thumb_worker(
        path: &Path,
        force_os_refresh: bool,
    ) -> std::sync::mpsc::Receiver<Option<(u32, Vec<u8>)>> {
        let (tx, rx) = std::sync::mpsc::channel();
        let bg_path = path.to_path_buf();
        let sync_os = force_os_refresh || crate::os_integration::is_os_thumbnails_enabled();
        std::thread::spawn(move || {
            // RAM guardrail: skip full-file thumbnail decoding for oversized non-media files
            let max_bytes = max_file_bytes();
            let disk_len = std::fs::metadata(&bg_path).map(|m| m.len()).unwrap_or(0);
            if max_bytes > 0 && disk_len > max_bytes && !crate::detector::is_media_extension(&bg_path) {
                let _ = tx.send(None);
                if force_os_refresh {
                    crate::os_integration::refresh_os_thumbnail_for_path(&bg_path);
                }
                return;
            }
            let dim = 256u32;
            let res = crate::thumbnailer::render_file_thumbnail_card(&bg_path, dim)
                .ok()
                .map(|rgba| {
                    // Persist exact METADATA & OPTIONS preview bitmap so OS Explorer mirrors it bit-for-bit.
                    crate::thumbnailer::save_shared_preview_cache(&bg_path, dim, &rgba);
                    (dim, rgba)
                });
            let _ = tx.send(res);
            // Notify OS Explorer ONLY after the fresh cache file has been atomically written.
            if sync_os {
                crate::os_integration::refresh_os_thumbnail_for_path(&bg_path);
            }
        });
        rx
    }

    /// Throw / Open the active (or selected split-view) file with another external OS application.
    pub fn throw_active_file_open_with(&mut self) {
        let Some(idx) = self.active_tab else {
            return;
        };
        let Some(path) = self.tabs.get(idx).map(|t| t.metadata.full_path.clone()) else {
            return;
        };
        if !path.exists() {
            self.error_banner = Some(format!("FILE NOT FOUND: {}", path.display()));
            return;
        }
        if let Err(e) = open_with_external_app(&path) {
            self.error_banner = Some(format!("OPEN WITH FAILED: {}", e));
        }
    }

    pub fn reload_active_tab(&mut self) {
        let Some(idx) = self.active_tab else {
            return;
        };
        let Some(path) = self.tabs.get(idx).map(|t| t.metadata.full_path.clone()) else {
            return;
        };
        if !path.is_file() {
            self.error_banner = Some(format!("FILE NO LONGER EXISTS: {}", path.display()));
            return;
        }
        if let Some(fresh_tab) = self.build_tab_from_disk(&path, None, false) {
            self.tabs[idx] = fresh_tab;
            self.error_banner = None;
        }
        // Always refresh the in-app preview AND push to OS Explorer strictly after saving cache.
        self.tabs[idx].sidebar_thumb_tex = None;
        self.tabs[idx].sidebar_thumb_rx = Some(Self::spawn_sidebar_thumb_worker(&path, true));
    }

    pub fn open_file_with_state(&mut self, path: &Path, seek_secs: Option<f64>, start_paused: bool) {
        self.error_banner = None;

        if let Some(existing) = self.tabs.iter().position(|t| t.metadata.full_path == path) {
            self.active_tab = Some(existing);
            if let Some(s) = seek_secs {
                if let Some(ref mut tab) = self.tabs.get_mut(existing) {
                    if let Some(ref mut vp) = tab.video_player {
                        vp.seek_to(s);
                        if start_paused && vp.playing {
                            vp.toggle_play();
                        } else if !start_paused && !vp.playing {
                            vp.toggle_play();
                        }
                    } else if let Some(ref mut ap) = tab.audio_player {
                        ap.seek_to(s);
                        if start_paused && ap.playing {
                            ap.toggle_play();
                        } else if !start_paused && !ap.playing {
                            ap.toggle_play();
                        }
                    }
                }
            }
            return;
        }

        if let Some(new_tab) = self.build_tab_from_disk(path, seek_secs, start_paused) {
            self.tabs.push(new_tab);
            self.active_tab = Some(self.tabs.len() - 1);

            let pb = path.to_path_buf();
            self.recent_files.retain(|p| p != &pb);
            self.recent_files.insert(0, pb);
            self.recent_files.truncate(12);
        }
    }

    fn build_tab_from_disk(
        &mut self,
        path: &Path,
        seek_secs: Option<f64>,
        start_paused: bool,
    ) -> Option<OpenTab> {
        let ext_low = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let fast_header_only = crate::detector::is_media_extension(path)
            || crate::detector::detect_binary_extension(&ext_low).is_some();

        // Global RAM guardrail: check file size on disk BEFORE reading into memory!
        let disk_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let limit_bytes = max_file_bytes();
        if !fast_header_only && limit_bytes > 0 && disk_size > limit_bytes {
            let head = match read_header_bytes(path, 131_072) {
                Ok(b) => b,
                Err(e) => {
                    self.error_banner = Some(format!("FAILED TO OPEN {}: {}", path.display(), e));
                    return None;
                }
            };
            let report = build_large_file_guardrail_report(path, disk_size, limit_bytes, &head);
            let lines: Vec<String> = report.lines().map(|l| l.to_string()).collect();
            let metadata = FileMetadata::from_file(
                path,
                &head,
                Some("RAM GUARDRAIL"),
                Some("HEADER ONLY"),
                Some(&report),
            );
            let size_label = if disk_size >= 1024 * 1024 * 1024 {
                format!("{:.2} GB", disk_size as f64 / (1024.0 * 1024.0 * 1024.0))
            } else {
                format!("{:.1} MB", disk_size as f64 / (1024.0 * 1024.0))
            };
            let mut options = TextViewOptions::default();
            options.wrap = true;
            return Some(OpenTab {
                metadata,
                format: FileFormat::Text {
                    kind: crate::detector::TextKind::PlainText,
                    language: format!("LARGE FILE GUARD ({})", size_label),
                },
                text_content: Some(report),
                lines,
                options,
                image_options: ImageViewOptions::default(),
                image_data: None,
                image_tex_2d: None,
                image_tex_3d: None,
                pdf_data: None,
                pdf_options: PdfViewOptions::default(),
                pdf_tex: None,
                model3d_options: Model3DViewOptions::default(),
                model3d_data: None,
                model3d_loading: None,
                model3d_tex: None,
                audio_player: None,
                video_player: None,
                binary_state: None,
                data_state: None,
                system_state: None,
                electronics_state: None,
                archive_sec_state: None,
                font_state: None,
                office_state: None,
                notebook_textures: std::collections::HashMap::new(),
                sidebar_thumb_tex: None,
                sidebar_thumb_rx: None,
            });
        }

        // For audio, video & binary executables/packages, read only the first 64 KB header so multi-GB files open in <5ms!
        let bytes = if fast_header_only {
            match read_header_bytes(path, 65_536) {
                Ok(b) => b,
                Err(e) => {
                    self.error_banner = Some(format!("FAILED TO OPEN {}: {}", path.display(), e));
                    return None;
                }
            }
        } else {
            match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    self.error_banner = Some(format!("FAILED TO OPEN {}: {}", path.display(), e));
                    return None;
                }
            }
        };

        let format = detect_format(path, &bytes);
        let mut image_data: Option<LoadedImage> = None;
        let mut pdf_data: Option<LoadedPdf> = None;
        let model3d_data: Option<LoadedModel3D> = None;
        let mut model3d_loading: Option<std::sync::mpsc::Receiver<Result<LoadedModel3D, String>>> = None;
        let mut audio_player: Option<AudioPlayer> = None;
        let mut video_player: Option<VideoPlayer> = None;
        let mut binary_state: Option<BinaryViewerState> = None;
        let mut data_state: Option<DataViewerState> = None;
        let mut system_state: Option<SystemViewerState> = None;
        let mut electronics_state: Option<ElectronicsViewerState> = None;
        let mut archive_sec_state: Option<ArchiveSecurityState> = None;
        let mut font_state: Option<FontViewerState> = None;
        let mut office_state: Option<OfficeViewerState> = None;
        let (text_content, lines, enc, le) = match &format {
            FileFormat::Text { kind, .. } => {
                let decoded = decode_bytes(&bytes, *kind);
                let line_vec: Vec<String> = if decoded.text.is_empty() {
                    vec![String::new()]
                } else {
                    decoded.text.lines().map(|l| l.to_string()).collect()
                };
                (
                    Some(decoded.text),
                    line_vec,
                    Some(decoded.encoding_name),
                    Some(decoded.line_ending),
                )
            }
            FileFormat::Image { kind, .. } => match decode_image_file(path, &bytes, *kind) {
                Ok(img) => {
                    let info = format!("{}x{} {}", img.width, img.height, img.color_info);
                    image_data = Some(img);
                    (None, Vec::new(), Some(info), Some(if kind.is_vector() { "VECTOR".to_string() } else { "RASTER".to_string() }))
                }
                Err(e) => {
                    self.error_banner = Some(e);
                    return None;
                }
            },
            FileFormat::Pdf => match LoadedPdf::from_bytes(bytes.clone()) {
                Ok(doc) => {
                    let info = format!("{} PAGES", doc.page_count);
                    pdf_data = Some(doc);
                    (None, Vec::new(), Some(info), Some("PDF".to_string()))
                }
                Err(e) => {
                    self.error_banner = Some(e);
                    return None;
                }
            },
            FileFormat::Model3D { kind, .. } => {
                // Decode & tessellate 3D / CAD (STEP, IGES, BREP, GLB, PLY, etc.) off the UI thread
                // so the window never hits "Not Responding" during BRepMesh_IncrementalMesh or parsing!
                let (tx, rx) = std::sync::mpsc::channel();
                let bg_path = path.to_path_buf();
                let bg_bytes = bytes.clone();
                let bg_kind = *kind;
                std::thread::spawn(move || {
                    let res = decode_model3d_file(&bg_path, &bg_bytes, bg_kind);
                    let _ = tx.send(res);
                });
                model3d_loading = Some(rx);
                (None, Vec::new(), Some("LOADING 3D / CAD...".to_string()), Some("3D SCENE".to_string()))
            }
            FileFormat::Audio { .. } => {
                let ap = AudioPlayer::open_at(path, seek_secs, start_paused);
                let info = format!(
                    "{} · {} HZ",
                    ap.info.audio_codec.as_deref().unwrap_or("AUDIO"),
                    ap.info.sample_rate.max(44100)
                );
                audio_player = Some(ap);
                (None, Vec::new(), Some(info), Some("AUDIO".to_string()))
            }
            FileFormat::Video { .. } => {
                let vp = VideoPlayer::open_at(path, seek_secs, start_paused);
                let info = format!("{}x{} {:.0}FPS", vp.info.width, vp.info.height, vp.info.fps);
                video_player = Some(vp);
                (None, Vec::new(), Some(info), Some("VIDEO".to_string()))
            }
            FileFormat::Binary { kind, format_name } => {
                let bs = BinaryViewerState::load(path, *kind, format_name.clone());
                let info = format!("{} SECTIONS", bs.sections.len());
                binary_state = Some(bs);
                (None, Vec::new(), Some(info), Some("BINARY".to_string()))
            }
            FileFormat::Data { kind, format_name } => {
                let ds = DataViewerState::load(path, *kind, format_name.clone());
                let info = if !ds.sheets.is_empty() {
                    format!("{} SHEETS", ds.sheets.len())
                } else if !ds.tensors.is_empty() {
                    format!("{} TENSORS", ds.tensors.len())
                } else if !ds.geo_points.is_empty() {
                    format!("{} POINTS", ds.geo_points.len())
                } else {
                    "DATA".to_string()
                };
                data_state = Some(ds);
                (None, Vec::new(), Some(info), Some(kind.short_badge().to_string()))
            }
            FileFormat::Font { format_name } => {
                let fs = FontViewerState::load(path, format_name.clone());
                let info = format!("{} GLYPHS", fs.num_glyphs);
                font_state = Some(fs);
                (None, Vec::new(), Some(info), Some("FONT".to_string()))
            }
            FileFormat::Office { kind, format_name } => {
                let os = OfficeViewerState::load(path, *kind, format_name.clone());
                let info = if !os.slides.is_empty() {
                    format!("{} SLIDES", os.slides.len())
                } else {
                    format!("{} BLOCKS", os.blocks.len())
                };
                office_state = Some(os);
                (None, Vec::new(), Some(info), Some(kind.short_badge().to_string()))
            }
            FileFormat::System { kind, format_name } => {
                let ss = SystemViewerState::load(path, *kind, format_name.clone());
                let info = if !ss.entries.is_empty() {
                    format!("{} ENTRIES", ss.entries.len())
                } else {
                    format!("{} STRINGS", ss.strings.len())
                };
                system_state = Some(ss);
                (None, Vec::new(), Some(info), Some(kind.short_badge().to_string()))
            }
            FileFormat::Electronics { kind, format_name } => {
                let es = ElectronicsViewerState::load(path, *kind, format_name.clone());
                let info = if !es.pcb_segments.is_empty() || !es.pcb_pads.is_empty() {
                    format!("{} TRACES / {} PADS", es.pcb_segments.len(), es.pcb_pads.len())
                } else if !es.vcd_signals.is_empty() {
                    format!("{} SIGNALS", es.vcd_signals.len())
                } else if !es.fw_blocks.is_empty() {
                    format!("{} BLOCKS", es.fw_blocks.len())
                } else {
                    "ELECTRONICS".to_string()
                };
                electronics_state = Some(es);
                (None, Vec::new(), Some(info), Some(kind.short_badge().to_string()))
            }
            FileFormat::ArchiveSecurity { kind, format_name } => {
                let st = ArchiveSecurityState::load(path, *kind, format_name.clone());
                let info = if !st.items.is_empty() {
                    format!("{} ITEMS", st.items.len())
                } else {
                    kind.short_badge().to_string()
                };
                archive_sec_state = Some(st);
                (None, Vec::new(), Some(info), Some(kind.short_badge().to_string()))
            }
            FileFormat::UnsupportedPhase { .. } => (None, Vec::new(), None, None),
        };

        let metadata = FileMetadata::from_file(
            path,
            &bytes,
            enc.as_deref(),
            le.as_deref(),
            text_content.as_deref(),
        );

        let mut options = TextViewOptions::default();
        if let FileFormat::Text { kind, .. } = &format {
            options.wrap = !matches!(kind, crate::detector::TextKind::SourceCode | crate::detector::TextKind::Log | crate::detector::TextKind::Nfo);
        }

        let sidebar_thumb_rx = Some(Self::spawn_sidebar_thumb_worker(path, false));

        Some(OpenTab {
            metadata,
            format,
            text_content,
            lines,
            options,
            image_options: {
                let mut opts = ImageViewOptions::default();
                if image_data.is_some() {
                    let list = crate::viewers::media_probe::discover_sibling_playlist(
                        path,
                        crate::detector::is_image_extension,
                    );
                    opts.folder_idx = list.iter().position(|p| p == path).unwrap_or(0);
                    opts.folder_images = list;
                }
                opts
            },
            image_data,
            image_tex_2d: None,
            image_tex_3d: None,
            pdf_data,
            pdf_options: PdfViewOptions::default(),
            pdf_tex: None,
            model3d_options: model3d_data
                .as_ref()
                .map(Model3DViewOptions::for_model)
                .unwrap_or_default(),
            model3d_data,
            model3d_loading,
            model3d_tex: None,
            audio_player,
            video_player,
            binary_state,
            data_state,
            system_state,
            electronics_state,
            archive_sec_state,
            font_state,
            office_state,
            notebook_textures: std::collections::HashMap::new(),
            sidebar_thumb_tex: None,
            sidebar_thumb_rx,
        })
    }

    fn pick_files_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            for p in paths {
                self.open_file(&p);
            }
        }
    }

    fn toggle_tab_in_split(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if let Some(pos) = self.split_group.iter().position(|&i| i == idx) {
            self.split_group.remove(pos);
            if self.split_group.len() < 2 {
                self.split_group.clear();
            }
        } else {
            if self.split_group.is_empty() {
                if let Some(active) = self.active_tab {
                    if active != idx && active < self.tabs.len() {
                        self.split_group.push(active);
                    }
                }
            }
            if self.split_group.len() < 4 && !self.split_group.contains(&idx) {
                self.split_group.push(idx);
            }
            self.active_tab = Some(idx);
        }
    }

    fn sync_split_weights(&mut self, count: usize) {
        if count == 0 {
            self.split_weights.clear();
            return;
        }
        let sum: f32 = self.split_weights.iter().sum();
        if self.split_weights.len() != count || !sum.is_finite() || sum <= 0.01 {
            self.split_weights = vec![1.0 / count as f32; count];
        } else {
            for w in &mut self.split_weights {
                *w /= sum;
            }
        }
    }

    fn ungroup_split(&mut self) {
        self.split_group.clear();
        self.split_weights.clear();
    }

    fn reorder_tab(&mut self, from: usize, to: usize) {
        let len = self.tabs.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);

        let remap = |idx: usize| -> usize {
            if idx == from {
                to
            } else if from < to {
                if idx > from && idx <= to {
                    idx - 1
                } else {
                    idx
                }
            } else if idx >= to && idx < from {
                idx + 1
            } else {
                idx
            }
        };

        if let Some(a) = self.active_tab {
            self.active_tab = Some(remap(a));
        }
        for s_idx in &mut self.split_group {
            *s_idx = remap(*s_idx);
        }
    }

    fn extract_media_handoff(&self, idx: usize) -> (Option<f64>, bool) {
        let Some(tab) = self.tabs.get(idx) else {
            return (None, false);
        };
        if let Some(ref vp) = tab.video_player {
            return (Some(vp.position_secs), !vp.playing);
        }
        if let Some(ref ap) = tab.audio_player {
            return (Some(ap.position_secs), !ap.playing);
        }
        (None, false)
    }

    fn tear_off_tab(&mut self, idx: usize) {
        let Some(path) = self.tabs.get(idx).map(|t| t.metadata.full_path.clone()) else {
            return;
        };
        let (seek_secs, start_paused) = self.extract_media_handoff(idx);
        // Pause source tab immediately so there is zero audio overlap while the new window opens
        if let Some(tab) = self.tabs.get_mut(idx) {
            if let Some(ref mut vp) = tab.video_player {
                if vp.playing { vp.toggle_play(); }
            }
            if let Some(ref mut ap) = tab.audio_player {
                if ap.playing { ap.toggle_play(); }
            }
        }
        match crate::ipc::spawn_new_window_with_file(&path, seek_secs, start_paused) {
            Ok(()) => {
                if self.tabs.len() > 1 {
                    self.close_tab(idx);
                }
            }
            Err(e) => {
                self.error_banner = Some(format!("FAILED TO OPEN NEW WINDOW: {}", e));
            }
        }
    }

    fn send_tab_to_oldest(&mut self, idx: usize, ctx: &egui::Context) {
        let Some(path) = self.tabs.get(idx).map(|t| t.metadata.full_path.clone()) else {
            return;
        };
        let (seek_secs, start_paused) = self.extract_media_handoff(idx);
        match crate::ipc::send_file_to_oldest_other_instance(
            &path,
            self.instance_server.port(),
            seek_secs,
            start_paused,
        ) {
            Ok(()) => {
                self.close_tab(idx);
                if self.tabs.is_empty() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Err(e) => {
                self.error_banner = Some(format!("CANNOT MERGE TAB: {}", e.to_uppercase()));
            }
        }
    }

    fn poll_ipc_files(&mut self, ctx: &egui::Context) {
        let mut received_any = false;
        while let Ok(req) = self.instance_server.rx.try_recv() {
            self.open_request(req);
            received_any = true;
        }
        if received_any {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
        // Lightweight 250ms poll so OS "Open With" files appear immediately even when idle
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        self.split_group.retain(|&i| i != idx);
        for i in &mut self.split_group {
            if *i > idx {
                *i -= 1;
            }
        }
        if self.split_group.len() < 2 {
            self.split_group.clear();
        }
        if self.tabs.is_empty() {
            self.active_tab = None;
            self.search_open = false;
        } else if let Some(active) = self.active_tab {
            if active >= self.tabs.len() {
                self.active_tab = Some(self.tabs.len() - 1);
            } else if active > idx {
                self.active_tab = Some(active - 1);
            }
        }
    }

    fn resave_active_tab(&mut self) {
        let Some(idx) = self.active_tab else { return; };
        let Some(tab) = self.tabs.get(idx) else { return; };

        if let Some(ref img) = tab.image_data {
            let stem = tab
                .metadata
                .full_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("image");
            let ext = tab.metadata.extension.to_ascii_lowercase();
            let default_ext = match ext.as_str() {
                "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "tga" | "ico" | "qoi" => {
                    ext.as_str()
                }
                _ => "png",
            };
            let default_name = format!("{}_resaved.{}", stem, default_ext);

            let mut dialog = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image", &["png"])
                .add_filter("JPEG Image", &["jpg", "jpeg"])
                .add_filter("WebP Image", &["webp"])
                .add_filter("BMP Bitmap", &["bmp"])
                .add_filter("TIFF Image", &["tiff", "tif"])
                .add_filter("TGA Targa", &["tga"])
                .add_filter("ICO Icon", &["ico"])
                .add_filter("QOI Image", &["qoi"]);

            if let Some(parent) = tab.metadata.full_path.parent() {
                dialog = dialog.set_directory(parent);
            }

            if let Some(dest) = dialog.save_file() {
                if let Some(rgba) = img.current_rgba(tab.image_options.current_frame) {
                    match save_image_to_path(rgba, img.width, img.height, &dest) {
                        Ok(()) => {
                            self.saved_feedback = 2.0;
                            self.error_banner = None;
                        }
                        Err(e) => {
                            self.error_banner = Some(e);
                        }
                    }
                }
            }
        } else if let Some(ref doc) = tab.pdf_data {
            let stem = tab
                .metadata
                .full_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("document");
            let page_num = tab.pdf_options.current_page + 1;
            let suffix = tab.pdf_options.filter.label().to_ascii_lowercase();
            let default_name = format!("{}_p{}_{}.png", stem, page_num, suffix);

            let mut dialog = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("PNG Image (Current Rendered Page)", &["png"])
                .add_filter("JPEG Image (Current Rendered Page)", &["jpg", "jpeg"])
                .add_filter("WebP Image (Current Rendered Page)", &["webp"])
                .add_filter("PDF Document Copy", &["pdf"]);

            if let Some(parent) = tab.metadata.full_path.parent() {
                dialog = dialog.set_directory(parent);
            }

            if let Some(dest) = dialog.save_file() {
                let dest_ext = dest
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let res = if dest_ext == "pdf" {
                    std::fs::write(&dest, &doc.raw_bytes)
                        .map_err(|e| format!("Failed to save PDF copy: {}", e))
                } else {
                    save_image_to_path(
                        doc.active_rgba(),
                        doc.cached_width,
                        doc.cached_height,
                        &dest,
                    )
                };
                match res {
                    Ok(()) => {
                        self.saved_feedback = 2.0;
                        self.error_banner = None;
                    }
                    Err(e) => {
                        self.error_banner = Some(e);
                    }
                }
            }
        } else if let Some(ref text) = tab.text_content {
            let mut dialog = rfd::FileDialog::new().set_file_name(&tab.metadata.file_name);
            if let Some(parent) = tab.metadata.full_path.parent() {
                dialog = dialog.set_directory(parent);
            }
            if let Some(dest) = dialog.save_file() {
                match std::fs::write(&dest, text.as_bytes()) {
                    Ok(()) => {
                        self.saved_feedback = 2.0;
                        self.error_banner = None;
                    }
                    Err(e) => {
                        self.error_banner = Some(format!("Failed to save file: {}", e));
                    }
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut open_dialog = false;
        let mut save_active = false;
        let mut close_active = false;
        let mut toggle_search = false;
        let mut reload_active = false;
        let mut toggle_fullscreen = false;
        let mut zoom_delta = 0.0f32;
        let mut escape = false;

        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(egui::Key::O) {
                open_dialog = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::S) {
                save_active = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::W) {
                close_active = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::F) {
                toggle_search = true;
            }
            if i.key_pressed(egui::Key::F5) || (i.modifiers.command && i.key_pressed(egui::Key::R)) {
                reload_active = true;
            }
            if i.key_pressed(egui::Key::F11) {
                toggle_fullscreen = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::Equals) {
                zoom_delta = 1.5;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::Minus) {
                zoom_delta = -1.5;
            }
            if i.key_pressed(egui::Key::Escape) {
                escape = true;
            }
        });

        // Poll async 3D / CAD background loaders so STEP/IGES/large meshes never block UI
        let mut any_3d_loading = false;
        for tab in &mut self.tabs {
            let mut finished: Option<Result<LoadedModel3D, String>> = None;
            if let Some(ref rx) = tab.model3d_loading {
                match rx.try_recv() {
                    Ok(res) => finished = Some(res),
                    Err(std::sync::mpsc::TryRecvError::Empty) => any_3d_loading = true,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        finished = Some(Err("3D/CAD background decoder terminated unexpectedly".into()));
                    }
                }
            }
            if let Some(req_algo) = tab.model3d_options.step_redecode_requested.take() {
                tab.model3d_options.step_algo = req_algo;
                let bg_path = tab.metadata.full_path.clone();
                if bg_path.is_file() {
                    let model_based = req_algo == crate::viewers::model3d_viewer::StepMeshAlgorithm::ModelBased;
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = std::fs::read(&bg_path)
                            .map_err(|e| format!("Failed to read STEP file: {}", e))
                            .and_then(|bytes| {
                                crate::viewers::model3d_decode::decode_step_with_algorithm(
                                    &bg_path,
                                    &bytes,
                                    model_based,
                                )
                            });
                        let _ = tx.send(res);
                    });
                    tab.model3d_loading = Some(rx);
                    any_3d_loading = true;
                }
            }
            if let Some(res) = finished {
                tab.model3d_loading = None;
                match res {
                    Ok(m3d) => {
                        let info = if m3d.is_gaussian_splat() {
                            format!("{} SPLATS", m3d.splats.len())
                        } else {
                            format!("{} VERTS / {} TRIS", m3d.total_vertices(), m3d.total_triangles())
                        };
                        tab.metadata.encoding = info;
                        let prev_algo = tab.model3d_options.step_algo;
                        let had_model = tab.model3d_data.is_some();
                        if had_model {
                            tab.model3d_options.step_algo = prev_algo;
                            tab.model3d_options.hidden_meshes.clear();
                            tab.model3d_options.dirty = true;
                        } else {
                            let mut next_opts = Model3DViewOptions::for_model(&m3d);
                            next_opts.step_algo = prev_algo;
                            tab.model3d_options = next_opts;
                        }
                        tab.model3d_data = Some(m3d);
                    }
                    Err(e) => {
                        self.error_banner = Some(e);
                    }
                }
            }
        }
        // Poll async Explorer-synced sidebar thumbnail workers
        let mut any_thumb_loading = false;
        for tab in &mut self.tabs {
            let mut thumb_done: Option<Option<(u32, Vec<u8>)>> = None;
            if let Some(ref rx) = tab.sidebar_thumb_rx {
                match rx.try_recv() {
                    Ok(res) => thumb_done = Some(res),
                    Err(std::sync::mpsc::TryRecvError::Empty) => any_thumb_loading = true,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => thumb_done = Some(None),
                }
            }
            if let Some(opt_buf) = thumb_done {
                tab.sidebar_thumb_rx = None;
                if let Some((dim, rgba)) = opt_buf {
                    let ci = egui::ColorImage::from_rgba_unmultiplied(
                        [dim as usize, dim as usize],
                        &rgba,
                    );
                    let tex = ctx.load_texture(
                        format!("ufo_sidebar_thumb_{}", tab.metadata.full_path.display()),
                        ci,
                        egui::TextureOptions::LINEAR,
                    );
                    tab.sidebar_thumb_tex = Some(tex);
                    ctx.request_repaint();
                }
            }
        }
        if any_3d_loading || any_thumb_loading {
            ctx.request_repaint();
        }

        if reload_active {
            self.reload_active_tab();
        }
        if toggle_fullscreen {
            self.trigger_fullscreen_toggle(ctx);
        }
        if open_dialog {
            self.pick_files_dialog();
        }
        if save_active {
            self.resave_active_tab();
        }
        if close_active {
            if let Some(idx) = self.active_tab {
                self.close_tab(idx);
            }
        }
        if toggle_search && self.active_tab.is_some() {
            self.search_open = !self.search_open;
            if self.search_open {
                self.focus_search = true;
            }
        }
        if zoom_delta != 0.0 {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if tab.pdf_data.is_some() {
                        let factor = if zoom_delta > 0.0 { 1.25 } else { 1.0 / 1.25 };
                        tab.pdf_options
                            .set_zoom_target(tab.pdf_options.zoom_spring.target * factor);
                    } else if tab.image_data.is_some() {
                        let factor = if zoom_delta > 0.0 { 1.25 } else { 1.0 / 1.25 };
                        tab.image_options
                            .set_zoom_target(tab.image_options.zoom_spring.target * factor);
                    } else {
                        tab.options.font_size =
                            (tab.options.font_size + zoom_delta).clamp(10.0, 28.0);
                    }
                }
            }
        }
        // Native touchpad pinch-to-zoom font scaling for text, markdown, HTML, code & structured docs
        let pinch_zoom = ctx.input(|i| i.zoom_delta());
        if (pinch_zoom - 1.0).abs() > 0.002 {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if tab.pdf_data.is_none()
                        && tab.image_data.is_none()
                        && tab.model3d_data.is_none()
                    {
                        tab.options.font_size =
                            (tab.options.font_size * pinch_zoom).clamp(9.0, 32.0);
                        ctx.request_repaint();
                    }
                }
            }
        }
        if escape {
            let had_popup = self.search_open
                || self.paste_mode
                || self.color_picker_open
                || self.clock_calendar_open;
            self.search_open = false;
            self.paste_mode = false;
            self.color_picker_open = false;
            self.clock_calendar_open = false;
            let is_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            if !had_popup && is_fs {
                self.trigger_fullscreen_toggle(ctx);
            }
        }

        // Media playback shortcuts (Space, Left/Right, J/L, M, C) when no text field is focused
        if !ctx.wants_keyboard_input() {
            let (space, left, right, key_j, key_l, key_m, key_c) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Space),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::J),
                    i.key_pressed(egui::Key::L),
                    i.key_pressed(egui::Key::M),
                    i.key_pressed(egui::Key::C),
                )
            });
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if let Some(ref mut ap) = tab.audio_player {
                        if space { ap.toggle_play(); }
                        if left { ap.seek_relative(-5.0); }
                        if right { ap.seek_relative(5.0); }
                        if key_j { ap.seek_relative(-10.0); }
                        if key_l { ap.seek_relative(10.0); }
                        if key_m { ap.muted = !ap.muted; ap.apply_volume(); }
                    } else if let Some(ref mut vp) = tab.video_player {
                        if space { vp.toggle_play(); }
                        if left { vp.seek_relative(-5.0); }
                        if right { vp.seek_relative(5.0); }
                        if key_j { vp.seek_relative(-10.0); }
                        if key_l { vp.seek_relative(10.0); }
                        if key_m { vp.muted = !vp.muted; vp.apply_volume(); }
                        if key_c && !vp.subtitle_cues.is_empty() {
                            vp.subtitles_enabled = !vp.subtitles_enabled;
                        }
                    }
                }
            }
        }
    }

    fn trigger_fullscreen_toggle(&mut self, ctx: &egui::Context) {
        let (is_fs, is_max) = ctx.input(|i| {
            (
                i.viewport().fullscreen.unwrap_or(false),
                i.viewport().maximized.unwrap_or(false),
            )
        });
        if !is_fs {
            self.fs_exit_revealed = false;
            self.fs_hud_t = 0.0;
            self.fs_hud_spring.snap(0.0);
            if is_max {
                self.was_maximized_before_fs = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                self.pending_fs_enter = 2;
                ctx.request_repaint();
            } else {
                self.was_maximized_before_fs = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            }
        } else {
            self.fs_exit_revealed = false;
            self.fs_hud_t = 0.0;
            self.fs_hud_spring.snap(0.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            if self.was_maximized_before_fs {
                self.pending_max_restore = 2;
                ctx.request_repaint();
            }
        }
    }

    fn process_pending_viewport_transitions(&mut self, ctx: &egui::Context) {
        if self.pending_fs_enter > 0 {
            self.pending_fs_enter -= 1;
            if self.pending_fs_enter == 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            } else {
                ctx.request_repaint();
            }
        }
        if self.pending_max_restore > 0 {
            self.pending_max_restore -= 1;
            if self.pending_max_restore == 0 {
                self.was_maximized_before_fs = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            } else {
                ctx.request_repaint();
            }
        }
    }

    /// Chrome-style distraction-free Fullscreen HUD:
    /// - Smooth critically-damped top-edge `[ FIT ] ( CORNERS_IN ) [ FILL ]` with premultiplied alpha fade (zero white flash)
    /// - Bottom-center PDF Page Navigation `[ < ] PAGE X / Y [ > ]` + arrow/PgUp/PgDn shortcuts
    fn render_fullscreen_exit_overlay(&mut self, ctx: &egui::Context, p: &Palette) {
        let screen = ctx.screen_rect();
        let pointer_pos = ctx.input(|i| i.pointer.hover_pos());
        let pointer_y = pointer_pos.map(|pos| pos.y - screen.top());

        match pointer_y {
            Some(y) if y <= 10.0 => {
                self.fs_exit_revealed = true;
            }
            Some(y) if y <= 96.0 && self.fs_exit_revealed => {}
            _ => {
                self.fs_exit_revealed = false;
            }
        }

        // Snappy frame-rate-independent cubic ease (0.14s) with explicit repaint — zero lag in Light & Dark mode!
        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.033);
        let target_t = if self.fs_exit_revealed { 1.0f32 } else { 0.0f32 };
        let speed = 1.0 / 0.14;
        if (self.fs_hud_t - target_t).abs() > 0.001 {
            if self.fs_hud_t < target_t {
                self.fs_hud_t = (self.fs_hud_t + dt * speed).min(1.0);
            } else {
                self.fs_hud_t = (self.fs_hud_t - dt * speed).max(0.0);
            }
            ctx.request_repaint();
        } else {
            self.fs_hud_t = target_t;
        }
        let inv = 1.0 - self.fs_hud_t;
        let anim = 1.0 - inv * inv * inv; // crisp ease-out cubic
        self.fs_hud_spring.value = anim;

        // Determine Fit/Fill state for focused tab
        let (is_fit_active, is_fill_active) = self
            .active_tab
            .and_then(|i| self.tabs.get(i))
            .map(|tab| {
                if tab.image_data.is_some() {
                    (
                        tab.image_options.scale_mode == ImageScaleMode::Fit,
                        tab.image_options.scale_mode == ImageScaleMode::Fill,
                    )
                } else if tab.pdf_data.is_some() {
                    (
                        tab.pdf_options.scale_mode == PdfScaleMode::Fit,
                        tab.pdf_options.scale_mode == PdfScaleMode::Fill,
                    )
                } else if let Some(ref vp) = tab.video_player {
                    (
                        vp.scale_mode == VideoScaleMode::Fit,
                        vp.scale_mode == VideoScaleMode::Fill,
                    )
                } else if tab.model3d_data.is_some() {
                    (tab.model3d_options.orthographic, !tab.model3d_options.orthographic)
                } else {
                    (tab.options.wrap, !tab.options.wrap)
                }
            })
            .unwrap_or((false, false));

        let mut click_fit = false;
        let mut click_exit = false;
        let mut click_fill = false;

        if anim > 0.005 {
            let pill_w = 68.0;
            let pill_h = 34.0;
            let center_d = 46.0;
            let gap = 12.0;
            let total_w = pill_w + gap + center_d + gap + pill_w;
            let center_x = screen.center().x;
            let top_y = screen.top() - center_d - 8.0 + (center_d + 26.0) * anim;
            let hud_pos = Pos2::new(center_x - total_w * 0.5, top_y);

            egui::Area::new(egui::Id::new("ufo_fs_chrome_hud"))
                .order(egui::Order::Foreground)
                .fixed_pos(hud_pos)
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;

                        // 1. Left: FIT pill
                        let (fit_rect, fit_resp) =
                            ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::click());
                        paint_fs_pill(
                            ui.painter(),
                            fit_rect,
                            "FIT",
                            is_fit_active,
                            fit_resp.hovered(),
                            anim,
                            p,
                        );
                        let fit_resp = fit_resp.on_hover_cursor(CursorIcon::PointingHand);
                        track_tooltip(&fit_resp, "FIT CONTENT TO SCREEN");
                        if fit_resp.clicked() {
                            click_fit = true;
                        }

                        // 2. Center: Circular Exit Fullscreen button (CORNERS_IN)
                        let (exit_rect, exit_resp) =
                            ui.allocate_exact_size(Vec2::splat(center_d), Sense::click());
                        let hovered = exit_resp.hovered();
                        let bg = if hovered {
                            with_alpha(p.accent, anim)
                        } else {
                            with_alpha(p.bg_canvas, 0.94 * anim)
                        };
                        let icon_col = if hovered {
                            with_alpha(p.on_accent, anim)
                        } else {
                            with_alpha(p.accent, anim)
                        };
                        let ring_col = with_alpha(p.accent, anim);
                        let painter = ui.painter();
                        painter.circle_filled(exit_rect.center(), center_d * 0.5, bg);
                        painter.circle_stroke(
                            exit_rect.center(),
                            center_d * 0.5,
                            Stroke::new(1.6_f32, ring_col),
                        );
                        painter.text(
                            exit_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            egui_phosphor::regular::CORNERS_IN,
                            FontId::proportional(21.0),
                            icon_col,
                        );
                        let exit_resp = exit_resp.on_hover_cursor(CursorIcon::PointingHand);
                        track_tooltip(&exit_resp, "EXIT FULLSCREEN (F11 / ESC)");
                        if exit_resp.clicked() {
                            click_exit = true;
                        }

                        // 3. Right: FILL pill
                        let (fill_rect, fill_resp) =
                            ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::click());
                        paint_fs_pill(
                            ui.painter(),
                            fill_rect,
                            "FILL",
                            is_fill_active,
                            fill_resp.hovered(),
                            anim,
                            p,
                        );
                        let fill_resp = fill_resp.on_hover_cursor(CursorIcon::PointingHand);
                        track_tooltip(&fill_resp, "FILL SCREEN EDGE-TO-EDGE");
                        if fill_resp.clicked() {
                            click_fill = true;
                        }
                    });
                });
        }

        if click_fit {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if tab.image_data.is_some() {
                        tab.image_options.set_fit();
                    } else if tab.pdf_data.is_some() {
                        tab.pdf_options.set_fit();
                    } else if let Some(ref mut vp) = tab.video_player {
                        vp.scale_mode = VideoScaleMode::Fit;
                    } else if tab.model3d_data.is_some() {
                        tab.model3d_options.reset_view();
                    } else {
                        tab.options.wrap = true;
                    }
                    ctx.request_repaint();
                }
            }
        }
        if click_fill {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    if tab.image_data.is_some() {
                        tab.image_options.set_fill();
                    } else if tab.pdf_data.is_some() {
                        tab.pdf_options.set_fill();
                    } else if let Some(ref mut vp) = tab.video_player {
                        vp.scale_mode = VideoScaleMode::Fill;
                    } else if tab.model3d_data.is_some() {
                        tab.model3d_options.dist_spring.target = 1.65;
                        tab.model3d_options.dirty = true;
                    } else {
                        tab.options.wrap = false;
                    }
                    ctx.request_repaint();
                }
            }
        }
        if click_exit {
            self.trigger_fullscreen_toggle(ctx);
        }

        // Fullscreen PDF Page Change Floating Pill (bottom-center) + Keyboard Prev/Next
        let pdf_nav_info = self.active_tab.and_then(|idx| {
            let tab = self.tabs.get(idx)?;
            let doc = tab.pdf_data.as_ref()?;
            if doc.page_count > 1 {
                Some((idx, tab.pdf_options.current_page, doc.page_count))
            } else {
                None
            }
        });

        if let Some((tab_idx, cur_page, total_pages)) = pdf_nav_info {
            let mut page_delta: i32 = 0;
            ctx.input(|i| {
                if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::PageUp) {
                    page_delta = -1;
                } else if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::PageDown) {
                    page_delta = 1;
                }
            });

            let pill_w = 186.0;
            let pill_h = 36.0;
            let nav_pos = Pos2::new(
                screen.center().x - pill_w * 0.5,
                screen.bottom() - pill_h - 18.0,
            );
            let near_bottom = pointer_pos.map_or(false, |pos| {
                (pos.x - screen.center().x).abs() < 150.0 && (screen.bottom() - pos.y) < 110.0
            });
            let nav_vis = ctx.animate_bool_with_time(
                egui::Id::new("ufo_fs_pdf_nav_hover"),
                near_bottom,
                0.15,
            );
            let opacity = 0.52 + 0.44 * nav_vis;

            egui::Area::new(egui::Id::new("ufo_fs_pdf_page_nav"))
                .order(egui::Order::Foreground)
                .fixed_pos(nav_pos)
                .show(ctx, |ui| {
                    let (bar_rect, _) =
                        ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::hover());
                    let painter = ui.painter();
                    painter.rect(
                        bar_rect,
                        CornerRadius::same(18),
                        p.bg_canvas.gamma_multiply(opacity),
                        Stroke::new(1.2_f32, p.accent.gamma_multiply(opacity)),
                        StrokeKind::Inside,
                    );

                    let prev_rect = Rect::from_min_size(
                        Pos2::new(bar_rect.left() + 4.0, bar_rect.top() + 3.0),
                        Vec2::new(34.0, pill_h - 6.0),
                    );
                    let next_rect = Rect::from_min_size(
                        Pos2::new(bar_rect.right() - 38.0, bar_rect.top() + 3.0),
                        Vec2::new(34.0, pill_h - 6.0),
                    );

                    let prev_resp = ui
                        .interact(prev_rect, egui::Id::new("ufo_fs_pdf_prev"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let next_resp = ui
                        .interact(next_rect, egui::Id::new("ufo_fs_pdf_next"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);

                    if prev_resp.hovered() {
                        painter.rect_filled(prev_rect, CornerRadius::same(14), p.accent.gamma_multiply(opacity));
                    }
                    if next_resp.hovered() {
                        painter.rect_filled(next_rect, CornerRadius::same(14), p.accent.gamma_multiply(opacity));
                    }

                    painter.text(
                        prev_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        egui_phosphor::regular::CARET_LEFT,
                        FontId::proportional(16.0),
                        if prev_resp.hovered() {
                            p.on_accent.gamma_multiply(opacity)
                        } else {
                            p.accent.gamma_multiply(opacity)
                        },
                    );
                    painter.text(
                        bar_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{} / {}", cur_page + 1, total_pages),
                        FontId::monospace(12.0),
                        p.text_primary.gamma_multiply(opacity),
                    );
                    painter.text(
                        next_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        egui_phosphor::regular::CARET_RIGHT,
                        FontId::proportional(16.0),
                        if next_resp.hovered() {
                            p.on_accent.gamma_multiply(opacity)
                        } else {
                            p.accent.gamma_multiply(opacity)
                        },
                    );

                    track_tooltip(&prev_resp, "PREVIOUS PDF PAGE (LEFT ARROW)");
                    track_tooltip(&next_resp, "NEXT PDF PAGE (RIGHT ARROW)");
                    if prev_resp.clicked() {
                        page_delta = -1;
                    }
                    if next_resp.clicked() {
                        page_delta = 1;
                    }
                });

            if page_delta != 0 {
                if let Some(tab) = self.tabs.get_mut(tab_idx) {
                    let next = (cur_page as i32 + page_delta).clamp(0, (total_pages - 1) as i32) as usize;
                    if next != tab.pdf_options.current_page {
                        tab.pdf_options.current_page = next;
                        tab.pdf_options.page_dirty = true;
                        tab.pdf_options.filter_dirty = true;
                        ctx.request_repaint();
                    }
                }
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            self.open_file(&path);
        }
    }
}

#[inline]
fn with_alpha(c: Color32, alpha_scale: f32) -> Color32 {
    let a = ((c.a() as f32) * alpha_scale.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn read_header_bytes(path: &Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

fn paint_fs_pill(
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    active: bool,
    hovered: bool,
    opacity: f32,
    p: &Palette,
) {
    let t = opacity.clamp(0.0, 1.0);
    let (bg, fg, stroke_col) = if active || hovered {
        (
            with_alpha(p.accent, t),
            with_alpha(p.on_accent, t),
            with_alpha(p.accent, t),
        )
    } else {
        (
            with_alpha(p.bg_canvas, 0.94 * t),
            with_alpha(p.accent, t),
            with_alpha(p.accent, t),
        )
    };
    painter.rect_filled(rect, CornerRadius::same(17), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(17),
        Stroke::new(1.4_f32, stroke_col),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::monospace(11.5),
        fg,
    );
}

impl eframe::App for UfoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        begin_tooltip_frame(ctx);

        // 00. Intercept main window close (X / Alt+F4 / taskbar) when files are open
        if ctx.input(|i| i.viewport().close_requested())
            && !self.tabs.is_empty()
            && !self.force_close_confirmed
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_confirm_open = true;
        }

        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.033);

        if self.theme_dirty {
            apply_theme(ctx, &self.theme_cfg);
            self.theme_cfg.save();
            self.theme_dirty = false;
        }

        if self.copied_feedback > 0.0 {
            self.copied_feedback = (self.copied_feedback - dt).max(0.0);
            ctx.request_repaint();
        }
        if self.saved_feedback > 0.0 {
            self.saved_feedback = (self.saved_feedback - dt).max(0.0);
            ctx.request_repaint();
        }

        self.poll_ipc_files(ctx);
        self.process_pending_viewport_transitions(ctx);
        self.handle_shortcuts(ctx);
        self.handle_dropped_files(ctx);

        let is_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));

        // Smooth spring animation for sidebar collapse / expand (respecting user-resized width)
        let max_sidebar_w = (ctx.screen_rect().width() * 0.55).clamp(360.0, 620.0);
        self.sidebar_width = self.sidebar_width.clamp(230.0, max_sidebar_w);
        self.sidebar_width_spring.target = if !is_fullscreen && self.sidebar_open {
            self.sidebar_width
        } else {
            0.0
        };
        let sidebar_spring_moving = if self.sidebar_resizing && !is_fullscreen && self.sidebar_open {
            self.sidebar_width_spring.snap(self.sidebar_width);
            true
        } else {
            let moved = self.sidebar_width_spring.step(dt);
            if moved {
                ctx.request_repaint();
            }
            moved
        };
        let anim_sidebar_w = self.sidebar_width_spring.value.clamp(0.0, max_sidebar_w);
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("ufo_sidebar_animating"),
                sidebar_spring_moving || self.sidebar_resizing,
            );
        });

        let mut p = Palette::from_config(&self.theme_cfg);

        // 1. Right-hand collapsible System / Metadata Inspector panel (glides smoothly via spring)
        let mut sidebar_left_x = ctx.screen_rect().right();
        if !is_fullscreen && anim_sidebar_w > 4.0 {
            let panel_resp = egui::SidePanel::right("ufo_inspector")
                .resizable(false)
                .exact_width(anim_sidebar_w)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    let sidebar_actions = if let Some(idx) = self.active_tab {
                        if let Some(tab) = self.tabs.get_mut(idx) {
                            render_sidebar(
                                ui,
                                Some(&tab.metadata),
                                Some(&tab.format),
                                Some(tab.lines.as_slice()),
                                tab.image_data.as_mut(),
                                Some(&mut tab.image_options),
                                tab.sidebar_thumb_tex.as_ref(),
                                tab.pdf_data.as_ref(),
                                Some(&mut tab.pdf_options),
                                tab.model3d_data.as_mut(),
                                Some(&mut tab.model3d_options),
                                tab.audio_player.as_mut(),
                                tab.video_player.as_mut(),
                                &self.recent_files,
                                self.os_reg_status.as_deref(),
                                self.os_thumbs_enabled,
                                &p,
                            )
                        } else {
                            render_sidebar(
                                ui,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                None,
                                &self.recent_files,
                                self.os_reg_status.as_deref(),
                                self.os_thumbs_enabled,
                                &p,
                            )
                        }
                    } else {
                        render_sidebar(
                            ui,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            &self.recent_files,
                            self.os_reg_status.as_deref(),
                            self.os_thumbs_enabled,
                            &p,
                        )
                    };
                    if let Some(path) = sidebar_actions.open_recent {
                        self.open_file(&path);
                    }
                    if sidebar_actions.throw_open_with {
                        self.throw_active_file_open_with();
                    }
                    if sidebar_actions.register_open_with {
                        self.os_reg_status = Some(match crate::os_integration::register_open_with() {
                            Ok(msg) => format!("OK // {}", msg),
                            Err(e) => format!("ERR // {}", e),
                        });
                        self.os_thumbs_enabled = crate::os_integration::is_os_thumbnails_enabled();
                    }
                    if sidebar_actions.unregister_open_with {
                        self.os_reg_status = Some(match crate::os_integration::unregister_open_with() {
                            Ok(msg) => format!("OK // {}", msg),
                            Err(e) => format!("ERR // {}", e),
                        });
                        self.os_thumbs_enabled = crate::os_integration::is_os_thumbnails_enabled();
                    }
                    if sidebar_actions.toggle_os_thumbnails_request {
                        if self.os_thumbs_enabled {
                            self.os_reg_status =
                                Some(match crate::os_integration::disable_os_thumbnails() {
                                    Ok(msg) => format!("OK // {}", msg),
                                    Err(e) => format!("ERR // {}", e),
                                });
                            self.os_thumbs_enabled =
                                crate::os_integration::is_os_thumbnails_enabled();
                        } else {
                            self.os_thumb_warning_open = true;
                        }
                    }
                });
            sidebar_left_x = panel_resp.response.rect.left();
            if self.sidebar_open {
                let screen_r = ctx.screen_rect();
                let handle_rect = egui::Rect::from_min_max(
                    egui::pos2(sidebar_left_x - 3.5, screen_r.top() + 36.0),
                    egui::pos2(sidebar_left_x + 3.5, screen_r.bottom()),
                );
                egui::Area::new(egui::Id::new("ufo_sidebar_resize_handle"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(handle_rect.min)
                    .show(ctx, |ui| {
                        let (_, resp) = ui.allocate_exact_size(handle_rect.size(), egui::Sense::drag());
                        if resp.hovered() || resp.dragged() {
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                            ui.painter().line_segment(
                                [
                                    egui::pos2(handle_rect.center().x, handle_rect.top()),
                                    egui::pos2(handle_rect.center().x, handle_rect.bottom()),
                                ],
                                egui::Stroke::new(2.0_f32, p.accent.gamma_multiply(0.85)),
                            );
                        }
                        if resp.dragged() {
                            self.sidebar_resizing = true;
                            let dx = resp.drag_delta().x;
                            self.sidebar_width = (self.sidebar_width - dx).clamp(230.0, max_sidebar_w);
                            self.sidebar_width_spring.snap(self.sidebar_width);
                            ctx.request_repaint();
                        } else if self.sidebar_resizing && !resp.dragged() {
                            self.sidebar_resizing = false;
                        }
                    });
            }
        }

        // 2. Top frameless header bar & pill tabs (hidden in distraction-free F11 fullscreen)
        if !is_fullscreen {
            egui::TopBottomPanel::top("ufo_topbar")
                .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    let active_path = self
                        .active_tab
                        .and_then(|i| self.tabs.get(i))
                        .map(|t| t.metadata.full_path.display().to_string());

                    let descriptors: Vec<TabDescriptor<'_>> = self
                        .tabs
                        .iter()
                        .enumerate()
                        .map(|(i, t)| TabDescriptor {
                            title: &t.metadata.file_name,
                            active: self.active_tab == Some(i),
                            in_split_group: self.split_group.contains(&i),
                            media_playing: if let Some(ref ap) = t.audio_player {
                                Some(ap.playing)
                            } else if let Some(ref vp) = t.video_player {
                                Some(vp.playing)
                            } else {
                                None
                            },
                        })
                        .collect();

                    let has_other = self.instance_server.has_other_instances();
                    let top_actions = render_topbar(
                        ui,
                        self.logo_texture.as_ref(),
                        active_path.as_deref(),
                        &descriptors,
                        has_other,
                        &self.theme_cfg,
                        self.color_picker_open,
                        self.clock_calendar_open,
                        self.sidebar_open,
                        &p,
                    );

                    if let Some(idx) = top_actions.select_tab {
                        self.active_tab = Some(idx);
                    }
                    if let Some(idx) = top_actions.close_tab {
                        self.close_tab(idx);
                    }
                    if let Some(idx) = top_actions.toggle_split_tab {
                        self.toggle_tab_in_split(idx);
                    }
                    if top_actions.ungroup_all {
                        self.ungroup_split();
                    }
                    if let Some((from, to)) = top_actions.reorder_tab {
                        self.reorder_tab(from, to);
                    }
                    if let Some(idx) = top_actions.toggle_media_play {
                        if let Some(tab) = self.tabs.get_mut(idx) {
                            if let Some(ref mut ap) = tab.audio_player {
                                ap.toggle_play();
                            } else if let Some(ref mut vp) = tab.video_player {
                                vp.toggle_play();
                            }
                        }
                    }
                    if let Some(idx) = top_actions.send_to_oldest_tab {
                        self.send_tab_to_oldest(idx, ctx);
                    }
                    if let Some(idx) = top_actions.tear_off_tab {
                        self.tear_off_tab(idx);
                    }
                    if top_actions.open_new_file {
                        self.pick_files_dialog();
                    }
                    if top_actions.go_home {
                        self.active_tab = None;
                        self.search_open = false;
                    }
                    if top_actions.toggle_theme {
                        self.theme_cfg.mode = match self.theme_cfg.mode {
                            ThemeMode::Dark => ThemeMode::Light,
                            ThemeMode::Light => ThemeMode::Dark,
                        };
                        self.hex_input = color_to_hex(self.theme_cfg.active_slot(self.color_slot));
                        setup_fonts(ctx, &self.theme_cfg);
                        self.theme_dirty = true;
                    }
                    if top_actions.reload_active {
                        self.reload_active_tab();
                    }
                    if top_actions.toggle_color_picker {
                        self.color_picker_open = !self.color_picker_open;
                        self.hex_input = color_to_hex(self.theme_cfg.active_slot(self.color_slot));
                    }
                    if top_actions.toggle_clock_calendar {
                        self.clock_calendar_open = !self.clock_calendar_open;
                        if self.clock_calendar_open {
                            let now = chrono::Local::now();
                            self.cal_year = chrono::Datelike::year(&now);
                            self.cal_month = chrono::Datelike::month(&now);
                        }
                    }
                    if top_actions.toggle_fullscreen {
                        self.trigger_fullscreen_toggle(ctx);
                    }
                });
        }

        // Apply theme IMMEDIATELY if topbar toggled Dark/Light so PDF THEMED/DUOTONE updates on THIS exact frame!
        if self.theme_dirty {
            apply_theme(ctx, &self.theme_cfg);
            self.theme_cfg.save();
            p = Palette::from_config(&self.theme_cfg);
            self.theme_dirty = false;
            ctx.request_repaint();
        }

        // 3. Bottom viewer status & control bar (hidden in distraction-free F11 fullscreen)
        let mut request_resave = false;
        if !is_fullscreen {
            if let Some(idx) = self.active_tab {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    egui::TopBottomPanel::bottom("ufo_bottombar")
                        .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
                        .show(ctx, |ui| {
                            if let Some(ref img) = tab.image_data {
                                if render_image_bottom_bar(
                                    ui,
                                    img,
                                    &mut tab.image_options,
                                    self.saved_feedback,
                                    &p,
                                ) {
                                    request_resave = true;
                                }
                            } else if let Some(ref doc) = tab.pdf_data {
                                if render_pdf_bottom_bar(
                                    ui,
                                    doc,
                                    &mut tab.pdf_options,
                                    self.saved_feedback,
                                    "PDF",
                                    &p,
                                ) {
                                    request_resave = true;
                                }
                            } else if tab
                                .office_state
                                .as_ref()
                                .map_or(false, |o| o.prefer_pdf_view && o.pdf_bridge.is_ready())
                            {
                                let ext_badge = tab
                                    .metadata
                                    .extension
                                    .trim_start_matches('.')
                                    .to_uppercase();
                                let badge = if ext_badge.is_empty() {
                                    "DOC"
                                } else {
                                    ext_badge.as_str()
                                };
                                if let Some(ref mut off) = tab.office_state {
                                    if let Some(ref doc) = off.pdf_bridge.pdf {
                                        if render_pdf_bottom_bar(
                                            ui,
                                            doc,
                                            &mut off.pdf_bridge.pdf_opts,
                                            self.saved_feedback,
                                            badge,
                                            &p,
                                        ) {
                                            request_resave = true;
                                        }
                                    }
                                }
                            } else if let Some(ref model) = tab.model3d_data {
                                let act = render_model3d_bottom_bar(
                                    ui,
                                    model,
                                    &mut tab.model3d_options,
                                    &p,
                                );
                                if act.resave_file {
                                    request_resave = true;
                                }
                            } else if let Some(ref mut ap) = tab.audio_player {
                                render_audio_bottom_bar(ui, ap, &p);
                            } else if let Some(ref mut vp) = tab.video_player {
                                render_video_bottom_bar(ui, vp, &p);
                            } else if tab
                                .data_state
                                .as_ref()
                                .map_or(false, |d| !d.sheets.is_empty())
                            {
                                if let Some(ref mut data) = tab.data_state {
                                    if render_spreadsheet_bottom_bar(
                                        ui,
                                        data,
                                        self.saved_feedback,
                                        &p,
                                    ) {
                                        request_resave = true;
                                    }
                                }
                            } else if render_bottom_bar(
                                ui,
                                &tab.metadata,
                                &tab.format,
                                tab.text_content.as_deref(),
                                &mut tab.options,
                                &mut self.search_open,
                                &mut self.focus_search,
                                &mut self.copied_feedback,
                                self.saved_feedback,
                                &p,
                            ) {
                                request_resave = true;
                            }
                        });
                }
            }
        }
        if request_resave {
            self.resave_active_tab();
        }

        // 4. Floating Theme, Colors & System Fonts window (run before CentralPanel so live PDF filter updates same-frame!)
        if !is_fullscreen && self.color_picker_open && !self.system_fonts_scanned {
            self.system_fonts = crate::theme::scan_system_fonts();
            self.system_fonts_scanned = true;
        }
        if !is_fullscreen {
            let (theme_changed, fonts_changed) = render_color_picker_window(
                ctx,
                &mut self.color_picker_open,
                &mut self.theme_cfg,
                &mut self.color_slot,
                &mut self.hex_input,
                &self.system_fonts,
                &mut self.active_font_role,
                &mut self.font_search,
                &p,
            );
            if fonts_changed {
                setup_fonts(ctx, &self.theme_cfg);
            }
            if theme_changed || fonts_changed {
                apply_theme(ctx, &self.theme_cfg);
                self.theme_cfg.save();
                p = Palette::from_config(&self.theme_cfg);
                ctx.request_repaint();
            }
            render_clock_calendar_window(
                ctx,
                &mut self.clock_calendar_open,
                &mut self.cal_year,
                &mut self.cal_month,
                &mut self.clock_24h,
                &p,
            );
        }

        // 5. Central canvas: Landing screen or Active File Viewer (100% edge-to-edge in F11 fullscreen)
        let mut pending_open_link: Option<PathBuf> = None;
        let canvas_margin = if is_fullscreen {
            Margin::same(0)
        } else {
            Margin::symmetric(16, 12)
        };
        let mut pending_focus_tab: Option<usize> = None;
        let mut pending_detach_tab: Option<usize> = None;
        let in_split_mode = self.split_group.len() >= 2
            && self
                .active_tab
                .map_or(false, |a| self.split_group.contains(&a));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                if in_split_mode {
                    let group_indices: Vec<usize> = self
                        .split_group
                        .iter()
                        .copied()
                        .filter(|&i| i < self.tabs.len())
                        .collect();
                    let pane_count = group_indices.len().max(1);
                    self.sync_split_weights(pane_count);

                    let split_margin = if is_fullscreen {
                        Margin::same(0)
                    } else {
                        Margin::symmetric(12, 10)
                    };
                    egui::Frame::new()
                        .inner_margin(split_margin)
                        .show(ui, |ui| {
                            let avail = ui.available_rect_before_wrap();
                            let divider_w = if is_fullscreen { 6.0f32 } else { 8.0f32 };
                            let usable_w = (avail.width()
                                - divider_w * (pane_count.saturating_sub(1)) as f32)
                                .max(160.0 * pane_count as f32);
                            let pane_h = avail.height().max(120.0);
                            let ptr_pos = ui.ctx().input(|i| i.pointer.interact_pos());
                            let any_pressed = ui.ctx().input(|i| i.pointer.any_pressed());
                            let screen = ui.ctx().screen_rect();

                            // Guard fullscreen floating HUD & PDF nav pill so clicking FIT/FILL/EXIT never steals split-pane focus
                            let over_fs_overlay = is_fullscreen
                                && ptr_pos.map_or(false, |pos| {
                                    let over_top_hud = self.fs_hud_spring.value > 0.05
                                        && pos.y < screen.top() + 96.0
                                        && (pos.x - screen.center().x).abs() < 165.0;
                                    let over_pdf_nav = (screen.bottom() - pos.y) < 76.0
                                        && (pos.x - screen.center().x).abs() < 120.0;
                                    over_top_hud || over_pdf_nav
                                });

                            let mut x_cursor = avail.left();
                            let mut pane_rects: Vec<Rect> = Vec::with_capacity(pane_count);
                            let mut divider_rects: Vec<Rect> =
                                Vec::with_capacity(pane_count.saturating_sub(1));

                            for p_i in 0..pane_count {
                                let w = (self.split_weights[p_i] * usable_w).max(120.0);
                                let rect = Rect::from_min_size(
                                    Pos2::new(x_cursor, avail.top()),
                                    Vec2::new(w, pane_h),
                                );
                                pane_rects.push(rect);
                                x_cursor += w;
                                if p_i + 1 < pane_count {
                                    let div_rect = Rect::from_min_size(
                                        Pos2::new(x_cursor, avail.top()),
                                        Vec2::new(divider_w, pane_h),
                                    );
                                    divider_rects.push(div_rect);
                                    x_cursor += divider_w;
                                }
                            }

                            let over_any_divider = ptr_pos.map_or(false, |pos| {
                                divider_rects.iter().any(|r| r.expand(2.0).contains(pos))
                            });

                            // Handle draggable vertical split dividers (double-click resets equal widths)
                            let mut reset_equal = false;
                            for (d_i, div_rect) in divider_rects.iter().copied().enumerate() {
                                let div_resp = ui
                                    .interact(
                                        div_rect,
                                        egui::Id::new(("ufo_split_divider", d_i)),
                                        Sense::click_and_drag(),
                                    )
                                    .on_hover_cursor(CursorIcon::ResizeHorizontal);
                                track_tooltip(
                                    &div_resp,
                                    "DRAG TO RESIZE SPLIT PANES // DOUBLE-CLICK TO RESET",
                                );

                                if div_resp.double_clicked() {
                                    reset_equal = true;
                                } else if div_resp.dragged() {
                                    let dx = div_resp.drag_delta().x;
                                    if dx.abs() > 0.0 && usable_w > 1.0 {
                                        let delta_w = dx / usable_w;
                                        let min_w = 0.12f32;
                                        let combined =
                                            self.split_weights[d_i] + self.split_weights[d_i + 1];
                                        let new_left = (self.split_weights[d_i] + delta_w)
                                            .clamp(min_w, (combined - min_w).max(min_w));
                                        self.split_weights[d_i] = new_left;
                                        self.split_weights[d_i + 1] =
                                            (combined - new_left).max(min_w);
                                        ui.ctx().request_repaint();
                                    }
                                }

                                let active_div = div_resp.hovered() || div_resp.dragged();
                                let grip_h = if active_div { 54.0 } else { 32.0 };
                                let grip_w = if active_div { 3.5 } else { 2.0 };
                                let grip_rect = Rect::from_center_size(
                                    div_rect.center(),
                                    Vec2::new(grip_w, grip_h),
                                );
                                ui.painter().rect_filled(
                                    grip_rect,
                                    CornerRadius::same(2),
                                    if active_div {
                                        p.accent
                                    } else {
                                        p.border_subtle
                                    },
                                );
                            }
                            if reset_equal {
                                self.split_weights = vec![1.0 / pane_count as f32; pane_count];
                                ui.ctx().request_repaint();
                            }

                            for (p_i, tab_idx) in group_indices.iter().copied().enumerate() {
                                let pane_rect = pane_rects[p_i];
                                let is_focused = self.active_tab == Some(tab_idx);

                                if any_pressed && !over_fs_overlay && !over_any_divider {
                                    if let Some(pos) = ptr_pos {
                                        if pane_rect.contains(pos) {
                                            pending_focus_tab = Some(tab_idx);
                                        }
                                    }
                                }

                                // Outer pane frame with accent border on focused pane
                                let corner = if is_fullscreen {
                                    CornerRadius::ZERO
                                } else {
                                    CornerRadius::same(8)
                                };
                                let stroke = if is_focused {
                                    Stroke::new(1.5_f32, p.accent)
                                } else {
                                    Stroke::new(1.0_f32, p.border_subtle)
                                };
                                ui.painter().rect(
                                    pane_rect,
                                    corner,
                                    p.bg_canvas,
                                    stroke,
                                    StrokeKind::Inside,
                                );

                                // Subtle 2px top accent indicator in fullscreen so selected pane is unmistakable
                                if is_fullscreen && is_focused {
                                    let bar = Rect::from_min_size(
                                        pane_rect.min,
                                        Vec2::new(pane_rect.width(), 2.5),
                                    );
                                    ui.painter().rect_filled(bar, CornerRadius::ZERO, p.accent);
                                }

                                // Mini pane header (28px in windowed, 0px distraction-free in fullscreen)
                                let header_h = if is_fullscreen { 0.0 } else { 28.0 };
                                let header_rect = Rect::from_min_size(
                                    pane_rect.min,
                                    Vec2::new(pane_rect.width(), header_h),
                                );
                                if !is_fullscreen {
                                    ui.painter().rect_filled(
                                        header_rect,
                                        CornerRadius {
                                            nw: 8,
                                            ne: 8,
                                            sw: 0,
                                            se: 0,
                                        },
                                        if is_focused {
                                            p.bg_surface_alt
                                        } else {
                                            p.bg_surface
                                        },
                                    );
                                }

                                if let Some(tab) = self.tabs.get_mut(tab_idx) {
                                    if !is_fullscreen {
                                        let mut hdr_ui = ui.new_child(
                                            egui::UiBuilder::new()
                                                .max_rect(
                                                    header_rect.shrink2(Vec2::new(10.0, 2.0)),
                                                )
                                                .layout(egui::Layout::left_to_right(
                                                    egui::Align::Center,
                                                )),
                                        );
                                        hdr_ui.push_id(("split_hdr", tab_idx), |ui| {
                                            let dot_col =
                                                if is_focused { p.accent } else { p.text_muted };
                                            let (d_rect, _) = ui.allocate_exact_size(
                                                Vec2::new(8.0, 8.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                d_rect.center(),
                                                3.5,
                                                dot_col,
                                            );
                                            ui.add_space(4.0);
                                            let title_resp = ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(
                                                        tab.metadata.file_name.to_uppercase(),
                                                    )
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(if is_focused {
                                                        p.accent_text
                                                    } else {
                                                        p.text_secondary
                                                    })
                                                    .strong(),
                                                )
                                                .truncate()
                                                .sense(Sense::click()),
                                            );
                                            if title_resp.clicked() {
                                                pending_focus_tab = Some(tab_idx);
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    let detach = ui
                                                        .add(
                                                            egui::Label::new(
                                                                egui::RichText::new(
                                                                    egui_phosphor::regular::LINK_BREAK,
                                                                )
                                                                .size(12.5)
                                                                .color(p.text_secondary),
                                                            )
                                                            .sense(Sense::click()),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    track_tooltip(&detach, "UNGROUP THIS PANE");
                                                    if detach.clicked() {
                                                        pending_detach_tab = Some(tab_idx);
                                                    }

                                                    // Per-pane quick FILL & FIT mini buttons for Image & PDF panes
                                                    let supports_fit_fill =
                                                        tab.image_data.is_some()
                                                            || tab.pdf_data.is_some()
                                                            || tab.video_player.is_some();
                                                    if supports_fit_fill {
                                                        let is_fill = tab.image_data.is_some()
                                                            && tab.image_options.scale_mode
                                                                == ImageScaleMode::Fill
                                                            || tab.pdf_data.is_some()
                                                                && tab.pdf_options.scale_mode
                                                                    == PdfScaleMode::Fill
                                                            || tab.video_player.as_ref().map_or(
                                                                false,
                                                                |v| v.scale_mode == VideoScaleMode::Fill,
                                                            );
                                                        let is_fit = tab.image_data.is_some()
                                                            && tab.image_options.scale_mode
                                                                == ImageScaleMode::Fit
                                                            || tab.pdf_data.is_some()
                                                                && tab.pdf_options.scale_mode
                                                                    == PdfScaleMode::Fit
                                                            || tab.video_player.as_ref().map_or(
                                                                false,
                                                                |v| v.scale_mode == VideoScaleMode::Fit,
                                                            );

                                                        let fill_lbl = ui
                                                            .add(
                                                                egui::Label::new(
                                                                    egui::RichText::new("FILL")
                                                                        .monospace()
                                                                        .size(9.5)
                                                                        .strong()
                                                                        .color(if is_fill {
                                                                            p.accent_text
                                                                        } else {
                                                                            p.text_muted
                                                                        }),
                                                                )
                                                                .sense(Sense::click()),
                                                            )
                                                            .on_hover_cursor(
                                                                CursorIcon::PointingHand,
                                                            );
                                                        track_tooltip(
                                                            &fill_lbl,
                                                            "FILL THIS SPLIT PANE",
                                                        );
                                                        if fill_lbl.clicked() {
                                                            pending_focus_tab = Some(tab_idx);
                                                            if tab.image_data.is_some() {
                                                                tab.image_options.set_fill();
                                                            } else if tab.pdf_data.is_some() {
                                                                tab.pdf_options.set_fill();
                                                            } else if let Some(ref mut vp) = tab.video_player {
                                                                vp.scale_mode = VideoScaleMode::Fill;
                                                            }
                                                            ui.ctx().request_repaint();
                                                        }

                                                        let fit_lbl = ui
                                                            .add(
                                                                egui::Label::new(
                                                                    egui::RichText::new("FIT")
                                                                        .monospace()
                                                                        .size(9.5)
                                                                        .strong()
                                                                        .color(if is_fit {
                                                                            p.accent_text
                                                                        } else {
                                                                            p.text_muted
                                                                        }),
                                                                )
                                                                .sense(Sense::click()),
                                                            )
                                                            .on_hover_cursor(
                                                                CursorIcon::PointingHand,
                                                            );
                                                        track_tooltip(
                                                            &fit_lbl,
                                                            "FIT CONTENT TO THIS SPLIT PANE",
                                                        );
                                                        if fit_lbl.clicked() {
                                                            pending_focus_tab = Some(tab_idx);
                                                            if tab.image_data.is_some() {
                                                                tab.image_options.set_fit();
                                                            } else if tab.pdf_data.is_some() {
                                                                tab.pdf_options.set_fit();
                                                            } else if let Some(ref mut vp) = tab.video_player {
                                                                vp.scale_mode = VideoScaleMode::Fit;
                                                            }
                                                            ui.ctx().request_repaint();
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    }
                                    // Pane body below mini header
                                    let pad = if is_fullscreen { 2.0 } else { 4.0 };
                                    let body_rect = Rect::from_min_max(
                                        Pos2::new(pane_rect.left() + pad, header_rect.bottom() + pad),
                                        Pos2::new(pane_rect.right() - pad, pane_rect.bottom() - pad),
                                    );
                                    let mut body_ui = ui.new_child(
                                        egui::UiBuilder::new()
                                            .max_rect(body_rect)
                                            .layout(egui::Layout::top_down(egui::Align::LEFT)),
                                    );
                                    body_ui.set_clip_rect(body_rect);
                                    body_ui.push_id(("split_body", tab_idx), |ui| {
                                        if let Some(ref mut img) = tab.image_data {
                                            render_image_viewer(
                                                ui,
                                                img,
                                                &mut tab.image_options,
                                                &mut tab.image_tex_2d,
                                                &mut tab.image_tex_3d,
                                                is_fullscreen,
                                                &p,
                                            );
                                        } else if let Some(ref mut doc) = tab.pdf_data {
                                            render_pdf_viewer(
                                                ui,
                                                doc,
                                                &mut tab.pdf_options,
                                                &mut tab.pdf_tex,
                                                &self.theme_cfg,
                                                is_fullscreen,
                                                &p,
                                            );
                                        } else if tab.model3d_loading.is_some() {
                                            ui.centered_and_justified(|ui| {
                                                ui.vertical_centered(|ui| {
                                                    ui.spinner();
                                                    ui.add_space(10.0);
                                                    ui.label(
                                                        egui::RichText::new("TESSELLATING 3D / CAD GEOMETRY...")
                                                            .monospace()
                                                            .size(12.0)
                                                            .color(p.accent),
                                                    );
                                                });
                                            });
                                        } else if let Some(ref mut model) = tab.model3d_data {
                                            render_model3d_viewer(
                                                ui,
                                                model,
                                                &mut tab.model3d_options,
                                                &mut tab.model3d_tex,
                                                self.wgpu_state.as_ref(),
                                                is_fullscreen,
                                                &p,
                                            );
                                        } else if let Some(ref mut ap) = tab.audio_player {
                                            let _ = render_audio_viewer(ui, ap, &p);
                                        } else if let Some(ref mut vp) = tab.video_player {
                                            render_video_viewer(ui, vp, self.wgpu_state.as_ref(), is_fullscreen, &p);
                                        } else if let Some(ref mut bin) = tab.binary_state {
                                            render_binary_viewer(ui, bin, &p);
                                        } else if let Some(ref mut data) = tab.data_state {
                                            render_data_viewer(ui, data, &self.theme_cfg, &p);
                                        } else if let Some(ref mut font) = tab.font_state {
                                            render_font_viewer(ui, font, &self.theme_cfg, &p);
                                        } else if let Some(ref mut off) = tab.office_state {
                                            render_office_viewer(ui, off, &self.theme_cfg, &p);
                                        } else if let Some(ref mut sys) = tab.system_state {
                                            render_system_viewer(ui, sys, &p);
                                        } else if let Some(ref mut elec) = tab.electronics_state {
                                            render_electronics_viewer(ui, elec, &p);
                                        } else if let Some(ref mut arch) = tab.archive_sec_state {
                                            render_archive_security_viewer(ui, arch, &p);
                                        if let Some(ext_path) = arch.pending_open_path.take() {
                                            pending_open_link = Some(ext_path);
                                        }
                                        } else {
                                            let act = render_document_body(
                                                ui,
                                                &tab.metadata.full_path,
                                                &tab.format,
                                                tab.text_content.as_deref(),
                                                &tab.lines,
                                                &mut self.image_cache,
                                                &mut tab.notebook_textures,
                                                &mut tab.options,
                                                &p,
                                            );
                                            if act.open_file.is_some() {
                                                pending_open_link = act.open_file;
                                            }
                                        }
                                        sync_tab_media_path(tab);
                                    });
                                }
                            }
                        });
                } else if let Some(idx) = self.active_tab {
                    if let Some(tab) = self.tabs.get_mut(idx) {
                        egui::Frame::new()
                            .inner_margin(canvas_margin)
                            .show(ui, |ui| {
                                if let Some(ref mut img) = tab.image_data {
                                    render_image_viewer(
                                        ui,
                                        img,
                                        &mut tab.image_options,
                                        &mut tab.image_tex_2d,
                                        &mut tab.image_tex_3d,
                                        is_fullscreen,
                                        &p,
                                    );
                                } else if let Some(ref mut doc) = tab.pdf_data {
                                    render_pdf_viewer(
                                        ui,
                                        doc,
                                        &mut tab.pdf_options,
                                        &mut tab.pdf_tex,
                                        &self.theme_cfg,
                                        is_fullscreen,
                                        &p,
                                    );
                                } else if tab.model3d_loading.is_some() {
                                    ui.centered_and_justified(|ui| {
                                        ui.vertical_centered(|ui| {
                                            ui.spinner();
                                            ui.add_space(10.0);
                                            ui.label(
                                                egui::RichText::new("TESSELLATING 3D / CAD GEOMETRY...")
                                                    .monospace()
                                                    .size(12.0)
                                                    .color(p.accent),
                                            );
                                        });
                                    });
                                } else if let Some(ref mut model) = tab.model3d_data {
                                    render_model3d_viewer(
                                        ui,
                                        model,
                                        &mut tab.model3d_options,
                                        &mut tab.model3d_tex,
                                        self.wgpu_state.as_ref(),
                                        is_fullscreen,
                                        &p,
                                    );
                                } else if let Some(ref mut ap) = tab.audio_player {
                                    let _ = render_audio_viewer(ui, ap, &p);
                                } else if let Some(ref mut vp) = tab.video_player {
                                    render_video_viewer(ui, vp, self.wgpu_state.as_ref(), is_fullscreen, &p);
                                } else if let Some(ref mut bin) = tab.binary_state {
                                    render_binary_viewer(ui, bin, &p);
                                } else if let Some(ref mut data) = tab.data_state {
                                    render_data_viewer(ui, data, &self.theme_cfg, &p);
                                } else if let Some(ref mut font) = tab.font_state {
                                    render_font_viewer(ui, font, &self.theme_cfg, &p);
                                } else if let Some(ref mut off) = tab.office_state {
                                    render_office_viewer(ui, off, &self.theme_cfg, &p);
                                } else if let Some(ref mut sys) = tab.system_state {
                                    render_system_viewer(ui, sys, &p);
                                } else if let Some(ref mut elec) = tab.electronics_state {
                                    render_electronics_viewer(ui, elec, &p);
                                } else if let Some(ref mut arch) = tab.archive_sec_state {
                                    render_archive_security_viewer(ui, arch, &p);
                                        if let Some(ext_path) = arch.pending_open_path.take() {
                                            pending_open_link = Some(ext_path);
                                        }
                                } else {
                                    let act = render_document_body(
                                        ui,
                                        &tab.metadata.full_path,
                                        &tab.format,
                                        tab.text_content.as_deref(),
                                        &tab.lines,
                                        &mut self.image_cache,
                                        &mut tab.notebook_textures,
                                        &mut tab.options,
                                        &p,
                                    );
                                    pending_open_link = act.open_file;
                                }
                                sync_tab_media_path(tab);
                            });
                    }
                } else {
                    let landing_actions = render_landing(
                        ui,
                        &mut self.paste_mode,
                        &mut self.paste_input,
                        self.error_banner.as_deref(),
                        &p,
                    );
                    if landing_actions.choose_file {
                        self.pick_files_dialog();
                    }
                    if let Some(path_str) = landing_actions.open_pasted_path {
                        self.open_file(Path::new(&path_str));
                        self.paste_input.clear();
                        self.paste_mode = false;
                    }
                }
            });

        if let Some(f_idx) = pending_focus_tab {
            self.active_tab = Some(f_idx);
        }
        if let Some(d_idx) = pending_detach_tab {
            self.toggle_tab_in_split(d_idx);
        }
        if let Some(linked_path) = pending_open_link {
            self.open_file(&linked_path);
        }

        // 6. Floating chamfered collapse/expand handle tab (tracks spring-animated sidebar edge)
        if !is_fullscreen {
            if render_chamfered_toggle_tab(ctx, self.sidebar_open, sidebar_left_x, &p) {
                self.sidebar_open = !self.sidebar_open;
            }
        }

        // 7. Chrome-style top-edge Fullscreen HUD: [ FIT ] ( ⤢ ) [ FILL ]
        if is_fullscreen {
            self.render_fullscreen_exit_overlay(ctx, &p);
        }

        // 8. Frameless window edge/corner resizing (when not maximized/fullscreen)
        handle_frameless_resize(ctx);

        // 9. Caution modal for optional OS Explorer thumbnail hooks
        if self.os_thumb_warning_open {
            let screen = ctx.screen_rect();
            let caution_col = Color32::from_rgb(224, 168, 46);
            let caution_btn_fg = Color32::from_rgb(18, 18, 20);
            egui::Area::new(egui::Id::new("os_thumb_warning_scrim"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                    ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(180));
                });

            let mut do_proceed = false;
            let mut do_return = ctx.input(|i| i.key_pressed(egui::Key::Escape));

            egui::Window::new("os_thumb_warning_modal")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .fixed_size(egui::Vec2::new(500.0, 0.0))
                .frame(
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.5_f32, caution_col))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(22)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(egui_phosphor::regular::WARNING)
                                .size(22.0)
                                .color(caution_col),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new("CAUTION // SYSTEM THUMBNAILS")
                                .font(crate::theme::display_font(16.5))
                                .color(caution_col),
                        );
                    });
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.label(
                        egui::RichText::new(
                            "Enabling this option registers isolated OS thumbnail extensions (separate per-category \
                             Windows dllhost.exe handlers, or a Linux .thumbnailer entry) for formats your OS \
                             does not preview natively.",
                        )
                        .size(12.5)
                        .color(p.text_primary),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(
                            "• Changing system thumbnail providers can alter how files look across your folders \
                             and may occasionally cause slowdowns or thumbnail glitches in large directories.\n\
                             • Standard formats that your OS already thumbnails natively (PNG, JPG, MP4, etc.) \
                             automatically stay on your OS default.\n\
                             • This switch is OFF by default and can be turned off at any time.",
                        )
                        .size(12.0)
                        .color(p.text_secondary),
                    );
                    ui.add_space(12.0);

                    egui::Frame::new()
                        .fill(p.bg_canvas)
                        .stroke(Stroke::new(1.0_f32, p.border_subtle))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("HOW TO TURN OFF & CLEAR THUMBNAIL CACHE")
                                    .monospace()
                                    .size(10.5)
                                    .strong()
                                    .color(caution_col),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(
                                    "1. Turn OFF: Flip 'EXPLORER THUMBNAILS' back to OFF on this landing panel, \
                                     click the trash icon next to 'REGISTER OPEN WITH', or run:\n\
                                     ufo-neo.exe --unregister-open-with\n\
                                     2. Clear cache (Windows): Open Disk Cleanup -> check 'Thumbnails' -> OK.\n\
                                     3. Clear cache (Linux): Delete ~/.cache/thumbnails/* and reopen your file manager.",
                                )
                                .monospace()
                                .size(10.5)
                                .color(p.text_primary),
                            );
                        });

                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        let ret_btn = ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("  CANCEL (KEEP OFF)  ")
                                        .monospace()
                                        .size(11.5)
                                        .strong()
                                        .color(p.text_primary),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.2_f32, p.border_strong))
                                .corner_radius(CornerRadius::same(14))
                                .min_size(Vec2::new(160.0, 32.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if ret_btn.clicked() {
                            do_return = true;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let ok_btn = ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("  ENABLE THUMBNAILS  ")
                                            .monospace()
                                            .size(11.5)
                                            .strong()
                                            .color(caution_btn_fg),
                                    )
                                    .fill(caution_col)
                                    .corner_radius(CornerRadius::same(14))
                                    .min_size(Vec2::new(170.0, 32.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if ok_btn.clicked() {
                                do_proceed = true;
                            }
                        });
                    });
                });

            if do_return {
                self.os_thumb_warning_open = false;
            } else if do_proceed {
                self.os_thumb_warning_open = false;
                self.os_reg_status = Some(match crate::os_integration::enable_os_thumbnails() {
                    Ok(msg) => format!("OK // {}", msg),
                    Err(e) => format!("ERR // {}", e),
                });
                self.os_thumbs_enabled = crate::os_integration::is_os_thumbnails_enabled();
            }
        }

        // 9b. Main window close confirmation modal when files are open
        if self.close_confirm_open {
            let screen = ctx.screen_rect();
            let danger_col = p.status_error;
            let danger_btn_fg = if p.is_dark {
                Color32::from_rgb(0x11, 0x11, 0x11)
            } else {
                Color32::WHITE
            };
            egui::Area::new(egui::Id::new("close_confirm_scrim"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                    ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(180));
                });

            let mut do_close_app = false;
            let mut do_cancel_close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let open_count = self.tabs.len();
            let file_word = if open_count == 1 { "file is" } else { "files are" };

            egui::Area::new(egui::Id::new("close_confirm_modal"))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.8_f32, p.accent))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(22))
                        .show(ui, |ui| {
                            ui.set_width(376.0);
                            ui.spacing_mut().item_spacing = Vec2::ZERO;

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(
                                    egui::RichText::new(egui_phosphor::regular::WARNING)
                                        .size(21.0)
                                        .color(p.accent_text),
                                );
                                ui.label(
                                    egui::RichText::new("CLOSE UFO - NEO?")
                                        .font(crate::theme::display_font(16.5))
                                        .color(p.accent_text),
                                );
                            });

                            ui.add_space(12.0);
                            let (rule_rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 1.5),
                                egui::Sense::hover(),
                            );
                            ui.painter()
                                .rect_filled(rule_rect, CornerRadius::ZERO, p.accent);
                            ui.add_space(14.0);

                            let mut job = egui::text::LayoutJob::default();
                            let body_font = egui::FontId::proportional(13.5);
                            job.append(
                                &format!("{} open", open_count),
                                0.0,
                                egui::TextFormat {
                                    font_id: body_font.clone(),
                                    color: p.accent_text,
                                    ..Default::default()
                                },
                            );
                            job.append(
                                &format!(
                                    " {} currently loaded. Are you sure you want to close the application?",
                                    file_word
                                ),
                                0.0,
                                egui::TextFormat {
                                    font_id: body_font,
                                    color: p.text_primary,
                                    ..Default::default()
                                },
                            );
                            ui.label(job);

                            ui.add_space(20.0);
                            let gap = 12.0;
                            let btn_w = ((ui.available_width() - gap) * 0.5).max(120.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                let cancel_btn = ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("STAY OPEN")
                                                .monospace()
                                                .size(11.5)
                                                .strong()
                                                .color(p.on_accent),
                                        )
                                        .fill(p.accent)
                                        .corner_radius(CornerRadius::same(16))
                                        .min_size(Vec2::new(btn_w, 34.0)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if cancel_btn.clicked() {
                                    do_cancel_close = true;
                                }

                                let close_btn = ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("CLOSE APP")
                                                .monospace()
                                                .size(11.5)
                                                .strong()
                                                .color(danger_btn_fg),
                                        )
                                        .fill(danger_col)
                                        .corner_radius(CornerRadius::same(16))
                                        .min_size(Vec2::new(btn_w, 34.0)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if close_btn.clicked() {
                                    do_close_app = true;
                                }
                            });
                        });
                });

            if do_cancel_close {
                self.close_confirm_open = false;
            } else if do_close_app {
                self.close_confirm_open = false;
                self.force_close_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }

        // 10. Drag-and-drop hover overlay
        let is_hovering_file = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if is_hovering_file {
            let screen = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop_overlay"),
            ));
            painter.rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(190));
            painter.rect_stroke(
                screen.shrink(16.0),
                CornerRadius::same(16),
                Stroke::new(3.0_f32, p.accent),
                StrokeKind::Inside,
            );
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                "DROP FILE TO OPEN IN UFO-NEO",
                egui::FontId::proportional(24.0),
                p.accent,
            );
        }

        // 10. Smooth spring-following cursor tooltip overlay
        render_cursor_tooltip(
            ctx,
            &mut self.tooltip_state,
            p.bg_surface,
            p.text_primary,
            p.accent,
        );
    }
}

/// Enable smooth native resizing from all 4 edges & 4 corners when running frameless.
fn handle_frameless_resize(ctx: &egui::Context) {
    let is_max_or_fs = ctx.input(|i| {
        i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
    });
    if is_max_or_fs {
        return;
    }

    let screen = ctx.screen_rect();
    let edge = 5.0;
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };

    let left = pos.x <= screen.left() + edge;
    let right = pos.x >= screen.right() - edge;
    let top = pos.y <= screen.top() + edge;
    let bottom = pos.y >= screen.bottom() - edge;

    let (dir, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        _ => return,
    };

    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }

    let _ = (Pos2::ZERO, Rect::NOTHING, Sense::hover());
}

fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let img = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("ufo_logo", color_image, egui::TextureOptions::LINEAR))
}

pub fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(LOGO_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn sync_tab_media_path(tab: &mut OpenTab) {
    let ap_new = tab
        .audio_player
        .as_ref()
        .filter(|ap| ap.path != tab.metadata.full_path)
        .map(|ap| ap.path.clone());
    if let Some(new_path) = ap_new {
        let new_ext = new_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let b = read_header_bytes(&new_path, 65_536).unwrap_or_default();
        tab.format = detect_format(&new_path, &b);
        if crate::detector::detect_video_extension(&new_ext).is_some() {
            tab.metadata = FileMetadata::from_file(&new_path, &b, None, Some("VIDEO"), None);
            tab.audio_player = None;
            tab.video_player = Some(VideoPlayer::open_at(&new_path, None, false));
        } else {
            tab.metadata = FileMetadata::from_file(&new_path, &b, None, Some("AUDIO"), None);
        }
        return;
    }

    let vp_new = tab
        .video_player
        .as_ref()
        .filter(|vp| vp.path != tab.metadata.full_path)
        .map(|vp| vp.path.clone());
    if let Some(new_path) = vp_new {
        let new_ext = new_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let b = read_header_bytes(&new_path, 65_536).unwrap_or_default();
        tab.format = detect_format(&new_path, &b);
        if crate::detector::detect_audio_extension(&new_ext).is_some() {
            tab.metadata = FileMetadata::from_file(&new_path, &b, None, Some("AUDIO"), None);
            tab.video_player = None;
            tab.audio_player = Some(AudioPlayer::open_at(&new_path, None, false));
        } else {
            tab.metadata = FileMetadata::from_file(&new_path, &b, None, Some("VIDEO"), None);
        }
    }
}


static MAX_FILE_MB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(256);

/// Configure the global RAM guardrail threshold in MiB (0 = unlimited).
pub fn set_max_file_mb(mb: u64) {
    MAX_FILE_MB.store(mb, std::sync::atomic::Ordering::Relaxed);
}

/// Active RAM guardrail limit in bytes (0 = unlimited).
pub fn max_file_bytes() -> u64 {
    let mb = MAX_FILE_MB.load(std::sync::atomic::Ordering::Relaxed);
    mb.saturating_mul(1024 * 1024)
}

fn build_large_file_guardrail_report(
    path: &Path,
    disk_size: u64,
    limit_bytes: u64,
    head: &[u8],
) -> String {
    let size_gb = disk_size as f64 / (1024.0 * 1024.0 * 1024.0);
    let size_mb = disk_size as f64 / (1024.0 * 1024.0);
    let limit_mb = limit_bytes / (1024 * 1024);
    let mut out = String::new();
    out.push_str("========================================================================\n");
    out.push_str("  UFO NEO — RAM GUARDRAIL ACTIVE (SAFE HEADER-ONLY INSPECTION)\n");
    out.push_str("========================================================================\n\n");
    out.push_str(&format!("File:           {}\n", path.display()));
    out.push_str(&format!(
        "Size on Disk:   {:.2} GB ({:.1} MB / {} bytes)\n",
        size_gb, size_mb, disk_size
    ));
    out.push_str(&format!("Active Limit:   {} MB (--max-file-mb {})\n", limit_mb, limit_mb));
    out.push_str(&format!("Bytes Read:     {} bytes (header slice only — 0 GB loaded into RAM)\n\n", head.len()));
    out.push_str("To raise or disable this guardrail for a session, launch UFO-Neo with:\n");
    out.push_str("  ufo-neo --max-file-mb 2048 <file>   (set 2 GB limit)\n");
    out.push_str("  ufo-neo --max-file-mb 0 <file>      (disable limit)\n\n");

    // Special GGUF LLM weights header inspector (reads version, tensor count, KV count in <1ms)
    if head.len() >= 24 && &head[0..4] == b"GGUF" {
        let ver = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let tensors = u64::from_le_bytes([
            head[8], head[9], head[10], head[11], head[12], head[13], head[14], head[15],
        ]);
        let kv_count = u64::from_le_bytes([
            head[16], head[17], head[18], head[19], head[20], head[21], head[22], head[23],
        ]);
        out.push_str("------------------------------------------------------------------------\n");
        out.push_str("  GGUF MODEL HEADER DETECTED\n");
        out.push_str("------------------------------------------------------------------------\n");
        out.push_str(&format!("  Magic:            GGUF\n"));
        out.push_str(&format!("  Format Version:   v{}\n", ver));
        out.push_str(&format!("  Tensor Count:     {}\n", tensors));
        out.push_str(&format!("  Metadata KV Keys: {}\n\n", kv_count));
    }

    // Hex + ASCII dump of first 512 bytes
    out.push_str("------------------------------------------------------------------------\n");
    out.push_str("  HEADER HEX PREVIEW (FIRST 512 BYTES)\n");
    out.push_str("------------------------------------------------------------------------\n");
    let preview = &head[..head.len().min(512)];
    for (row_idx, chunk) in preview.chunks(16).enumerate() {
        let off = row_idx * 16;
        out.push_str(&format!("{:08X}  ", off));
        for i in 0..16 {
            if i < chunk.len() {
                out.push_str(&format!("{:02X} ", chunk[i]));
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for &b in chunk {
            let ch = if (0x20..=0x7E).contains(&b) { b as char } else { '.' };
            out.push(ch);
        }
        out.push_str("|\n");
    }
    out
}

/// Launch the OS native "Open With..." app chooser for the given file path.
fn open_with_external_app(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        #[repr(C)]
        struct OpenAsInfo {
            pcsz_file: *const u16,
            pcsz_class: *const u16,
            oaif_in_flags: u32,
        }
        #[link(name = "shell32")]
        extern "system" {
            fn SHOpenWithDialog(
                hwnd_parent: *mut std::ffi::c_void,
                poainfo: *const OpenAsInfo,
            ) -> i32;
        }
        #[link(name = "ole32")]
        extern "system" {
            fn CoInitializeEx(pv_reserved: *mut std::ffi::c_void, dw_co_init: u32) -> i32;
            fn CoUninitialize();
        }
        const OAIF_ALLOW_REGISTRATION: u32 = 0x0000_0001;
        const OAIF_EXEC: u32 = 0x0000_0004;
        const COINIT_APARTMENTTHREADED: u32 = 0x2;

        let raw_str = path.to_string_lossy();
        let clean_str = raw_str.strip_prefix(r"\\?\").unwrap_or(&raw_str);
        let wide: Vec<u16> = std::ffi::OsStr::new(clean_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        std::thread::spawn(move || unsafe {
            let hr_co = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            let info = OpenAsInfo {
                pcsz_file: wide.as_ptr(),
                pcsz_class: std::ptr::null(),
                oaif_in_flags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
            };
            let _ = SHOpenWithDialog(std::ptr::null_mut(), &info);
            if hr_co >= 0 {
                CoUninitialize();
            }
        });
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(app_path) = rfd::FileDialog::new()
            .set_directory("/Applications")
            .set_title("Open With Application")
            .pick_file()
        {
            std::process::Command::new("open")
                .arg("-a")
                .arg(app_path)
                .arg(path)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            std::process::Command::new("open")
                .arg(path)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(app_bin) = rfd::FileDialog::new()
            .set_directory("/usr/bin")
            .set_title("Select Application to Open File With")
            .pick_file()
        {
            std::process::Command::new(app_bin)
                .arg(path)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            std::process::Command::new("xdg-open")
                .arg(path)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
}

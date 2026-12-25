use crate::detector::{detect_format, FileFormat};
use crate::encoding::decode_bytes;
use crate::image_cache::ImageCache;
use crate::metadata::FileMetadata;
use crate::theme::{apply_theme, color_to_hex, setup_fonts, Palette, ThemeConfig, ThemeMode};
use crate::ui::landing::render_landing;
use crate::ui::sidebar::{render_chamfered_toggle_tab, render_sidebar};
use crate::ui::topbar::{
    render_bottom_bar, render_color_picker_window, render_topbar, TabDescriptor,
};
use crate::viewers::render_document_body;
use crate::viewers::text_common::TextViewOptions;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Margin, Pos2, Rect, ResizeDirection, Sense, Stroke,
    StrokeKind, TextureHandle,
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
}

pub struct UfoApp {
    tabs: Vec<OpenTab>,
    active_tab: Option<usize>,
    recent_files: Vec<PathBuf>,
    theme_cfg: ThemeConfig,
    color_picker_open: bool,
    hex_input: String,
    sidebar_open: bool,
    paste_mode: bool,
    paste_input: String,
    search_open: bool,
    focus_search: bool,
    error_banner: Option<String>,
    copied_feedback: f32,
    logo_texture: Option<TextureHandle>,
    image_cache: ImageCache,
    theme_dirty: bool,
    was_maximized_before_fs: bool,
    pending_fs_enter: u8,
    pending_max_restore: u8,
}

impl UfoApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_files: Vec<PathBuf>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let logo_texture = load_logo_texture(&cc.egui_ctx);
        let theme_cfg = ThemeConfig::default();
        apply_theme(&cc.egui_ctx, &theme_cfg);

        let mut app = Self {
            tabs: Vec::new(),
            active_tab: None,
            recent_files: Vec::new(),
            hex_input: color_to_hex(theme_cfg.active_accent()),
            theme_cfg,
            color_picker_open: false,
            sidebar_open: true,
            paste_mode: false,
            paste_input: String::new(),
            search_open: false,
            focus_search: false,
            error_banner: None,
            copied_feedback: 0.0,
            logo_texture,
            image_cache: ImageCache::default(),
            theme_dirty: false,
            was_maximized_before_fs: false,
            pending_fs_enter: 0,
            pending_max_restore: 0,
        };

        for path in initial_files {
            app.open_file(&path);
        }

        app
    }

    pub fn open_file(&mut self, path: &Path) {
        self.error_banner = None;

        if let Some(existing) = self.tabs.iter().position(|t| t.metadata.full_path == path) {
            self.active_tab = Some(existing);
            return;
        }

        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.error_banner = Some(format!("FAILED TO OPEN {}: {}", path.display(), e));
                return;
            }
        };

        let format = detect_format(path, &bytes);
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
            options.wrap = matches!(kind, crate::detector::TextKind::PlainText);
        }

        self.tabs.push(OpenTab {
            metadata,
            format,
            text_content,
            lines,
            options,
        });
        self.active_tab = Some(self.tabs.len() - 1);

        let pb = path.to_path_buf();
        self.recent_files.retain(|p| p != &pb);
        self.recent_files.insert(0, pb);
        self.recent_files.truncate(12);
    }

    fn pick_files_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            for p in paths {
                self.open_file(&p);
            }
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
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

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut open_dialog = false;
        let mut close_active = false;
        let mut toggle_search = false;
        let mut toggle_fullscreen = false;
        let mut zoom_delta = 0.0f32;
        let mut escape = false;

        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(egui::Key::O) {
                open_dialog = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::W) {
                close_active = true;
            }
            if i.modifiers.command && i.key_pressed(egui::Key::F) {
                toggle_search = true;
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

        if toggle_fullscreen {
            self.trigger_fullscreen_toggle(ctx);
        }
        if open_dialog {
            self.pick_files_dialog();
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
                    tab.options.font_size = (tab.options.font_size + zoom_delta).clamp(10.0, 28.0);
                }
            }
        }
        if escape {
            self.search_open = false;
            self.paste_mode = false;
            self.color_picker_open = false;
        }
    }

    /// Safely toggle F11 fullscreen without colliding with Win32 WS_MAXIMIZE (prevents bottom blue line).
    fn trigger_fullscreen_toggle(&mut self, ctx: &egui::Context) {
        let (is_fs, is_max) = ctx.input(|i| {
            (
                i.viewport().fullscreen.unwrap_or(false),
                i.viewport().maximized.unwrap_or(false),
            )
        });
        if !is_fs {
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

impl eframe::App for UfoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.theme_dirty {
            apply_theme(ctx, &self.theme_cfg);
            self.theme_dirty = false;
        }

        if self.copied_feedback > 0.0 {
            self.copied_feedback = (self.copied_feedback - ctx.input(|i| i.unstable_dt)).max(0.0);
            ctx.request_repaint();
        }

        self.process_pending_viewport_transitions(ctx);
        self.handle_shortcuts(ctx);
        self.handle_dropped_files(ctx);

        let p = Palette::from_config(&self.theme_cfg);

        // 1. Right-hand collapsible System / Metadata Inspector panel (with window controls)
        let mut sidebar_left_x = ctx.screen_rect().right() - SIDEBAR_WIDTH;
        if self.sidebar_open {
            let panel_resp = egui::SidePanel::right("ufo_inspector")
                .resizable(false)
                .exact_width(SIDEBAR_WIDTH)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    let active_tab = self.active_tab.and_then(|i| self.tabs.get(i));
                    let sidebar_actions = render_sidebar(
                        ui,
                        active_tab.map(|t| &t.metadata),
                        active_tab.map(|t| &t.format),
                        active_tab.map(|t| t.lines.as_slice()),
                        &self.recent_files,
                        &p,
                    );
                    if let Some(path) = sidebar_actions.open_recent {
                        self.open_file(&path);
                    }
                });
            sidebar_left_x = panel_resp.response.rect.left();
        }

        // 2. Top frameless header bar & pill tabs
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
                    })
                    .collect();

                let top_actions = render_topbar(
                    ui,
                    self.logo_texture.as_ref(),
                    active_path.as_deref(),
                    &descriptors,
                    &self.theme_cfg,
                    self.color_picker_open,
                    self.sidebar_open,
                    &p,
                );

                if let Some(idx) = top_actions.select_tab {
                    self.active_tab = Some(idx);
                }
                if let Some(idx) = top_actions.close_tab {
                    self.close_tab(idx);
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
                    self.hex_input = color_to_hex(self.theme_cfg.active_accent());
                    self.theme_dirty = true;
                }
                if top_actions.toggle_color_picker {
                    self.color_picker_open = !self.color_picker_open;
                    self.hex_input = color_to_hex(self.theme_cfg.active_accent());
                }
                if top_actions.toggle_fullscreen {
                    self.trigger_fullscreen_toggle(ctx);
                }
            });

        // 3. Bottom viewer status & control bar (when viewing a file)
        if let Some(idx) = self.active_tab {
            if let Some(tab) = self.tabs.get_mut(idx) {
                egui::TopBottomPanel::bottom("ufo_bottombar")
                    .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
                    .show(ctx, |ui| {
                        render_bottom_bar(
                            ui,
                            &tab.metadata,
                            &tab.format,
                            tab.text_content.as_deref(),
                            &mut tab.options,
                            &mut self.search_open,
                            &mut self.focus_search,
                            &mut self.copied_feedback,
                            &p,
                        );
                    });
            }
        }

        // 4. Central canvas: Landing screen or Active File Viewer
        let mut pending_open_link: Option<PathBuf> = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg_canvas).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                if let Some(idx) = self.active_tab {
                    if let Some(tab) = self.tabs.get_mut(idx) {
                        egui::Frame::new()
                            .inner_margin(Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                let act = render_document_body(
                                    ui,
                                    &tab.metadata.full_path,
                                    &tab.format,
                                    tab.text_content.as_deref(),
                                    &tab.lines,
                                    &mut self.image_cache,
                                    &mut tab.options,
                                    &p,
                                );
                                pending_open_link = act.open_file;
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

        if let Some(linked_path) = pending_open_link {
            self.open_file(&linked_path);
        }

        // 5. Floating chamfered collapse/expand handle tab seamlessly fused to sidebar edge
        if render_chamfered_toggle_tab(ctx, self.sidebar_open, sidebar_left_x, &p) {
            self.sidebar_open = !self.sidebar_open;
        }

        // 6. Floating Theme & Accent Color Picker window
        if render_color_picker_window(
            ctx,
            &mut self.color_picker_open,
            &mut self.theme_cfg,
            &mut self.hex_input,
            &p,
        ) {
            self.theme_dirty = true;
        }

        // 7. Frameless window edge/corner resizing (when not maximized/fullscreen)
        handle_frameless_resize(ctx);

        // 8. Drag-and-drop hover overlay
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
                Stroke::new(3.0, p.accent),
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

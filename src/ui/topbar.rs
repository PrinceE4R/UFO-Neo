use crate::detector::FileFormat;
use crate::metadata::{format_number, FileMetadata};
use crate::spring::track_tooltip;
use crate::theme::{
    badge_pill, color_to_hex, display_font, parse_hex_color, pill_button, pill_toggle,
    render_window_controls, styled_text_input, ColorSlot, Palette, ThemeConfig, ThemeMode,
    ACCENT_PRESETS, DEFAULT_DARK_MAJOR, DEFAULT_DARK_MINOR, DEFAULT_LIGHT_MAJOR,
    DEFAULT_LIGHT_MINOR, MINOR_DARK_PRESETS, MINOR_LIGHT_PRESETS,
};
use crate::viewers::image_decode::LoadedImage;
use crate::viewers::image_viewer::{ImageScaleMode, ImageViewOptions};
use crate::viewers::model3d_decode::LoadedModel3D;
use crate::viewers::model3d_viewer::{Model3DViewOptions, ShadingMode};
use crate::viewers::audio_viewer::AudioPlayer;
use crate::viewers::media_probe::format_timecode;
use crate::viewers::pdf_viewer::{LoadedPdf, PdfColorFilter, PdfScaleMode, PdfViewOptions};
use crate::viewers::video_viewer::{CrtMode, VideoPlayer, VideoScaleMode};
use crate::viewers::text_common::{count_search_matches, TextViewOptions};
use eframe::egui::{self, color_picker, Color32, CornerRadius, CursorIcon, Margin, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, Ui, Vec2, FontId, Response};

#[derive(Clone, Copy)]
struct TabDragState {
    idx: usize,
    start_pos: Pos2,
    cur_pos: Pos2,
}

pub struct TopBarActions {
    pub select_tab: Option<usize>,
    pub close_tab: Option<usize>,
    pub toggle_split_tab: Option<usize>,
    pub toggle_media_play: Option<usize>,
    pub reorder_tab: Option<(usize, usize)>,
    pub tear_off_tab: Option<usize>,
    pub send_to_oldest_tab: Option<usize>,
    pub ungroup_all: bool,
    pub open_new_file: bool,
    pub go_home: bool,
    pub toggle_theme: bool,
    pub toggle_color_picker: bool,
    pub toggle_clock_calendar: bool,
    pub reload_active: bool,
    pub toggle_fullscreen: bool,
}

pub struct TabDescriptor<'a> {
    pub title: &'a str,
    pub active: bool,
    pub in_split_group: bool,
    /// Some(true) = playing audio/video, Some(false) = paused audio/video, None = non-media tab
    pub media_playing: Option<bool>,
}

/// Top frameless header bar with draggable title region, UFO icon + "UNIVERSAL FILE OPENER" display text,
/// theme color picker pill, Dark/Light toggle, Fullscreen button, and pill tab strip.
#[allow(clippy::too_many_arguments)]
pub fn render_topbar(
    ui: &mut Ui,
    logo: Option<&TextureHandle>,
    active_path: Option<&str>,
    tabs: &[TabDescriptor<'_>],
    has_other_instances: bool,
    theme_cfg: &ThemeConfig,
    color_picker_open: bool,
    clock_calendar_open: bool,
    sidebar_open: bool,
    p: &Palette,
) -> TopBarActions {
    let mut actions = TopBarActions {
        select_tab: None,
        close_tab: None,
        toggle_split_tab: None,
        toggle_media_play: None,
        reorder_tab: None,
        tear_off_tab: None,
        send_to_oldest_tab: None,
        ungroup_all: false,
        open_new_file: false,
        go_home: false,
        toggle_theme: false,
        toggle_color_picker: false,
        toggle_clock_calendar: false,
        reload_active: false,
        toggle_fullscreen: false,
    };

    let ctx = ui.ctx().clone();
    let is_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 11))
        .show(ui, |ui| {
            // Row 1: Brand Logo + "UNIVERSAL FILE OPENER" + Draggable middle spacer + Right Controls
            let row_resp = ui.horizontal(|ui| {
                // Sleek framed brand pill (click to go home, hold & drag to move window!)
                let brand_resp = egui::Frame::new()
                    .fill(p.bg_surface)
                    .stroke(Stroke::new(1.0_f32, p.border_subtle))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(11, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            if let Some(tex) = logo {
                                let img = egui::Image::new(tex)
                                    .fit_to_exact_size(Vec2::new(24.0, 15.0))
                                    .tint(p.accent_text);
                                ui.add(img);
                            }
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new("UNIVERSAL FILE OPENER")
                                        .font(display_font(12.5))
                                        .color(p.accent_text),
                                )
                                .selectable(false),
                            );
                        });
                    })
                    .response
                    .interact(Sense::click_and_drag())
                    .on_hover_cursor(egui::CursorIcon::Grab);
                track_tooltip(&brand_resp, "CLICK: HOME  ·  DRAG: MOVE WINDOW");

                if brand_resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                } else if brand_resp.double_clicked() {
                    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                } else if brand_resp.clicked() {
                    actions.go_home = true;
                }

                if let Some(path) = active_path {
                    ui.add_space(6.0);
                    let display_path = truncate_path(path, 42);
                    let path_resp = egui::Frame::new()
                        .fill(p.bg_surface_alt)
                        .stroke(Stroke::new(1.0_f32, p.border_subtle))
                        .corner_radius(CornerRadius::same(13))
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(display_path.to_uppercase())
                                        .monospace()
                                        .size(10.5)
                                        .color(p.text_secondary),
                                )
                                .selectable(false),
                            );
                        })
                        .response
                        .interact(Sense::click_and_drag())
                        .on_hover_cursor(egui::CursorIcon::Grab);
                    track_tooltip(&path_resp, path);
                    if path_resp.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    } else if path_resp.double_clicked() {
                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // When the right sidebar is collapsed, show native window controls right here
                    if !sidebar_open {
                        render_window_controls(ui, p.text_primary, p.bg_surface_alt);
                        ui.add_space(6.0);
                    }

                    // Visual left-to-right order (emitted right-to-left):
                    // (calendar & clock) (theme) (scroll left) (scroll right) (reload) (full screen)

                    // 6. Fullscreen (F11) icon button (rightmost)
                    let fs_icon = if is_fullscreen {
                        egui_phosphor::regular::CORNERS_IN
                    } else {
                        egui_phosphor::regular::CORNERS_OUT
                    };
                    let fs_resp = pill_button(ui, fs_icon, is_fullscreen, p);
                    track_tooltip(&fs_resp, "FULLSCREEN (F11)");
                    if fs_resp.clicked() {
                        actions.toggle_fullscreen = true;
                    }

                    // 5. Reload current/selected tab from disk (between scroll right and fullscreen)
                    if !tabs.is_empty() {
                        let rel_resp = pill_button(
                            ui,
                            egui_phosphor::regular::ARROW_CLOCKWISE,
                            false,
                            p,
                        );
                        track_tooltip(&rel_resp, "RELOAD ACTIVE FILE (F5 / CTRL+R)");
                        if rel_resp.clicked() {
                            actions.reload_active = true;
                        }
                    }

                    // 4 & 3. Tab overflow scroll arrows (< and >) between Theme and Reload
                    let scroll_id_ref = egui::Id::new("ufo_tab_strip_scroll");
                    let tabs_overflow = !tabs.is_empty()
                        && ui
                            .ctx()
                            .data(|d| d.get_temp::<bool>(scroll_id_ref.with("overflow")))
                            .unwrap_or(false);
                    if tabs_overflow {
                        let cur_off = ui
                            .ctx()
                            .data(|d| d.get_temp::<f32>(scroll_id_ref.with("off")))
                            .unwrap_or(0.0);
                        let max_off = ui
                            .ctx()
                            .data(|d| d.get_temp::<f32>(scroll_id_ref.with("max_off")))
                            .unwrap_or(0.0);
                        let r_next = pill_button(
                            ui,
                            egui_phosphor::regular::CARET_RIGHT,
                            false,
                            p,
                        );
                        track_tooltip(&r_next, "SCROLL TABS RIGHT");
                        if r_next.clicked() {
                            let next = (cur_off + 220.0).min(max_off.max(0.0));
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(scroll_id_ref.with("pending_off"), next);
                            });
                            ui.ctx().request_repaint();
                        }
                        let r_prev = pill_button(
                            ui,
                            egui_phosphor::regular::CARET_LEFT,
                            false,
                            p,
                        );
                        track_tooltip(&r_prev, "SCROLL TABS LEFT");
                        if r_prev.clicked() {
                            let prev = (cur_off - 220.0).max(0.0);
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(scroll_id_ref.with("pending_off"), prev);
                            });
                            ui.ctx().request_repaint();
                        }
                    }

                    // 2. Unified THEME pill (Dark/Light + Major/Minor Colors + System Fonts)
                    let col_resp = unified_theme_pill(
                        ui,
                        theme_cfg.mode,
                        theme_cfg.active_major(),
                        theme_cfg.active_minor(),
                        color_picker_open,
                        p,
                    );
                    track_tooltip(&col_resp, "THEME, COLORS & FONTS");
                    if col_resp.clicked() {
                        actions.toggle_color_picker = true;
                    }

                    // 1. Calendar & Clock pill (leftmost of utility group)
                    let clk_resp = clock_calendar_pill(ui, clock_calendar_open, p);
                    track_tooltip(&clk_resp, "CALENDAR & CLOCK");
                    if clk_resp.clicked() {
                        actions.toggle_clock_calendar = true;
                    }

                    // Remaining middle header space acts as a native frameless window drag handle
                    let drag_w = ui.available_width().max(16.0);
                    let (_, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(drag_w, 28.0), Sense::click_and_drag());
                    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        let (is_max, is_fs) = ctx.input(|i| {
                            (
                                i.viewport().maximized.unwrap_or(false),
                                i.viewport().fullscreen.unwrap_or(false),
                            )
                        });
                        if is_fs {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                        }
                    }
                });
            });
            let _ = row_resp;

            // Row 2: Single-row Horizontally Scrollable Pill Tab Strip (never cut off!) + Pinned Controls
            if !tabs.is_empty() {
                let split_count = tabs.iter().filter(|t| t.in_split_group).count();
                ui.add_space(10.0);

                // Reserve right space only for optional 'UNGROUP (N)' button ('+' now lives inline right after the last tab!)
                let pinned_w = if split_count >= 2 { 122.0 } else { 0.0 };
                let total_row_w = ui.available_width();
                let scroll_w = (total_row_w - pinned_w - if pinned_w > 0.0 { 8.0 } else { 0.0 }).max(80.0);

                ui.horizontal(|ui| {
                    // Left/middle: horizontal scrollable strip with mouse-wheel horizontal scroll
                    let scroll_id = egui::Id::new("ufo_tab_strip_scroll");
                    let mut scroll_delta_x = 0.0f32;

                    ui.allocate_ui_with_layout(
                        Vec2::new(scroll_w, 32.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let strip_rect = ui.available_rect_before_wrap();
                            if ui.rect_contains_pointer(strip_rect) {
                                let wheel_y = ui.ctx().input(|i| i.smooth_scroll_delta.y);
                                let wheel_x = ui.ctx().input(|i| i.smooth_scroll_delta.x);
                                if wheel_x.abs() < 0.1 && wheel_y.abs() > 0.1 {
                                    scroll_delta_x = wheel_y;
                                }
                            }

                            let mut sa = egui::ScrollArea::horizontal()
                                .id_salt(scroll_id)
                                .max_width(scroll_w)
                                .drag_to_scroll(false)
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .auto_shrink([false, true]);
                            let pending_off: Option<f32> = ui
                                .ctx()
                                .data_mut(|d| {
                                    let v = d.get_temp::<f32>(scroll_id.with("pending_off"));
                                    if v.is_some() {
                                        d.remove::<f32>(scroll_id.with("pending_off"));
                                    }
                                    v
                                });
                            if let Some(target_off) = pending_off {
                                sa = sa.horizontal_scroll_offset(target_off.max(0.0));
                            } else if scroll_delta_x.abs() > 0.1 {
                                let cur_off = ui
                                    .ctx()
                                    .data(|d| d.get_temp::<f32>(scroll_id.with("off")))
                                    .unwrap_or(0.0);
                                let next_off = (cur_off - scroll_delta_x).max(0.0);
                                sa = sa.horizontal_scroll_offset(next_off);
                            }

                            let drag_id = egui::Id::new("ufo_tab_drag_state");
                            let mut drag_state: Option<TabDragState> =
                                ui.ctx().data(|d| d.get_temp(drag_id));
                            let mut tab_rects: Vec<Rect> = Vec::with_capacity(tabs.len());
                            let mut drag_finished = false;

                            let out = sa.show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    for (idx, tab) in tabs.iter().enumerate() {
                                        let is_dragging_this =
                                            drag_state.map_or(false, |ds| ds.idx == idx);
                                        let (fill, fg, stroke) = if tab.active {
                                            (p.accent, p.on_accent, Stroke::new(1.2_f32, p.accent))
                                        } else if tab.in_split_group {
                                            (
                                                p.bg_surface_alt,
                                                p.text_primary,
                                                Stroke::new(1.4_f32, p.accent),
                                            )
                                        } else {
                                            (
                                                p.bg_surface,
                                                p.text_primary,
                                                Stroke::new(1.0_f32, p.border_strong),
                                            )
                                        };
                                        let fill = if is_dragging_this {
                                            fill.gamma_multiply(0.55)
                                        } else {
                                            fill
                                        };

                                        let short_title = truncate_tab_title(tab.title, 24);

                                        let frame_resp = egui::Frame::new()
                                            .fill(fill)
                                            .stroke(stroke)
                                            .corner_radius(CornerRadius::same(16))
                                            .inner_margin(Margin::symmetric(11, 5))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    // Quick Play / Pause button directly on Audio & Video tabs!
                                                    if let Some(is_playing) = tab.media_playing {
                                                        let mp_icon = if is_playing {
                                                            egui_phosphor::regular::PAUSE
                                                        } else {
                                                            egui_phosphor::regular::PLAY
                                                        };
                                                        let mp_col = if tab.active {
                                                            fg
                                                        } else if is_playing {
                                                            p.accent_text
                                                        } else {
                                                            p.text_secondary
                                                        };
                                                        let mp_resp = ui
                                                            .add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(mp_icon)
                                                                        .size(12.0)
                                                                        .color(mp_col),
                                                                )
                                                                .selectable(false)
                                                                .sense(Sense::click()),
                                                            )
                                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                                        track_tooltip(
                                                            &mp_resp,
                                                            if is_playing {
                                                                "PAUSE MEDIA IN THIS TAB"
                                                            } else {
                                                                "PLAY MEDIA IN THIS TAB"
                                                            },
                                                        );
                                                        if mp_resp.clicked() {
                                                            actions.toggle_media_play = Some(idx);
                                                        }
                                                    }
                                                    if tab.in_split_group {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(
                                                                    egui_phosphor::regular::SQUARES_FOUR,
                                                                )
                                                                .size(11.5)
                                                                .color(if tab.active {
                                                                    fg
                                                                } else {
                                                                    p.accent_text
                                                                }),
                                                            )
                                                            .selectable(false),
                                                        );
                                                    }
                                                    let lbl = ui
                                                        .add(
                                                            egui::Label::new(
                                                                egui::RichText::new(
                                                                    short_title.to_uppercase(),
                                                                )
                                                                .monospace()
                                                                .size(11.5)
                                                                .color(fg)
                                                                .strong(),
                                                            )
                                                            .selectable(false)
                                                            .sense(Sense::click_and_drag()),
                                                        )
                                                        .on_hover_cursor(
                                                            if is_dragging_this {
                                                                egui::CursorIcon::Grabbing
                                                            } else {
                                                                egui::CursorIcon::PointingHand
                                                            },
                                                        );
                                                    track_tooltip(
                                                        &lbl,
                                                        &format!(
                                                            "{} · DRAG TO REORDER OR PULL OUT TO NEW WINDOW",
                                                            tab.title.to_uppercase()
                                                        ),
                                                    );
                                                    if lbl.clicked() {
                                                        actions.select_tab = Some(idx);
                                                    }
                                                    if lbl.drag_started_by(egui::PointerButton::Primary) {
                                                        if let Some(pos) = ui.ctx().pointer_interact_pos() {
                                                            drag_state = Some(TabDragState {
                                                                idx,
                                                                start_pos: pos,
                                                                cur_pos: pos,
                                                            });
                                                        }
                                                    }
                                                    if lbl.dragged_by(egui::PointerButton::Primary) {
                                                        if let (Some(ref mut ds), Some(pos)) =
                                                            (&mut drag_state, ui.ctx().pointer_interact_pos())
                                                        {
                                                            ds.cur_pos = pos;
                                                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                                            ui.ctx().request_repaint();
                                                        }
                                                    }
                                                    if lbl.drag_stopped_by(egui::PointerButton::Primary) {
                                                        drag_finished = true;
                                                    }
                                                    lbl.context_menu(|ui| {
                                                        if has_other_instances
                                                            && ui
                                                                .button(format!(
                                                                    "{} Back to Oldest Window",
                                                                    egui_phosphor::regular::ARROW_U_UP_LEFT
                                                                ))
                                                                .clicked()
                                                        {
                                                            actions.send_to_oldest_tab = Some(idx);
                                                            ui.close_menu();
                                                        }
                                                        if ui
                                                            .button(format!(
                                                                "{} Open in New Window",
                                                                egui_phosphor::regular::ARROW_SQUARE_OUT
                                                            ))
                                                            .clicked()
                                                        {
                                                            actions.tear_off_tab = Some(idx);
                                                            ui.close_menu();
                                                        }
                                                        if tabs.len() >= 2
                                                            && ui
                                                                .button(format!(
                                                                    "{} {}",
                                                                    egui_phosphor::regular::SQUARES_FOUR,
                                                                    if tab.in_split_group {
                                                                        "Ungroup from Split View"
                                                                    } else {
                                                                        "Add to Split View"
                                                                    }
                                                                ))
                                                                .clicked()
                                                        {
                                                            actions.toggle_split_tab = Some(idx);
                                                            ui.close_menu();
                                                        }
                                                        if ui
                                                            .button(format!(
                                                                "{} Close Tab",
                                                                egui_phosphor::regular::X
                                                            ))
                                                            .clicked()
                                                        {
                                                            actions.close_tab = Some(idx);
                                                            ui.close_menu();
                                                        }
                                                    });

                                                    if tabs.len() >= 2 {
                                                        let split_icon = if tab.in_split_group {
                                                            egui_phosphor::regular::LINK_BREAK
                                                        } else {
                                                            egui_phosphor::regular::SQUARES_FOUR
                                                        };
                                                        let split_resp = ui
                                                            .add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(split_icon)
                                                                        .size(12.0)
                                                                        .color(if tab.active {
                                                                            fg
                                                                        } else if tab.in_split_group
                                                                        {
                                                                            p.accent_text
                                                                        } else {
                                                                            p.text_muted
                                                                        }),
                                                                )
                                                                .selectable(false)
                                                                .sense(Sense::click()),
                                                            )
                                                            .on_hover_cursor(
                                                                egui::CursorIcon::PointingHand,
                                                            );
                                                        track_tooltip(
                                                            &split_resp,
                                                            if tab.in_split_group {
                                                                "UNGROUP TAB FROM SPLIT VIEW"
                                                            } else {
                                                                "GROUP INTO SIDE-BY-SIDE SPLIT VIEW"
                                                            },
                                                        );
                                                        if split_resp.clicked() {
                                                            actions.toggle_split_tab = Some(idx);
                                                        }
                                                    }

                                                    let close = ui
                                                        .add(
                                                            egui::Label::new(
                                                                egui::RichText::new(
                                                                    egui_phosphor::regular::X,
                                                                )
                                                                .size(12.0)
                                                                .color(fg),
                                                            )
                                                            .selectable(false)
                                                            .sense(Sense::click()),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    track_tooltip(&close, "CLOSE TAB");
                                                    if close.clicked() {
                                                        actions.close_tab = Some(idx);
                                                    }
                                                });
                                            });
                                        tab_rects.push(frame_resp.response.rect);
                                    }
                                    // '+' button sits inline immediately after the last tab!
                                    let plus_resp = pill_button(ui, egui_phosphor::regular::PLUS, false, p);
                                    track_tooltip(&plus_resp, "OPEN FILE (CTRL+O)");
                                    if plus_resp.clicked() {
                                        actions.open_new_file = true;
                                    }
                                });
                            });

                            // Visual feedback & drop handling for smooth tab reorder & intentional Chrome-style tear-off
                            if let Some(mut ds) = drag_state {
                                if let Some(ptr) = ui.ctx().input(|i| {
                                    i.pointer.interact_pos().or(i.pointer.hover_pos())
                                }) {
                                    ds.cur_pos = ptr;
                                }
                                let dy = (ds.cur_pos.y - ds.start_pos.y).abs();
                                let dx = (ds.cur_pos.x - ds.start_pos.x).abs();
                                let pulled_up = ds.cur_pos.y < strip_rect.top() - 24.0;
                                let pulled_down = ds.cur_pos.y > strip_rect.bottom() + 44.0;
                                // Dragging upward (or pulling out the sole tab of a secondary window) merges back into oldest window!
                                let will_send_oldest = has_other_instances
                                    && ((pulled_up && dy > 32.0)
                                        || (tabs.len() == 1 && (pulled_down || dy > 56.0)));
                                let will_tear_off = !will_send_oldest && tabs.len() > 1 && dy > 72.0 && pulled_down;

                                if drag_finished || !ui.ctx().input(|i| i.pointer.primary_down()) {
                                    if will_send_oldest && ds.idx < tabs.len() {
                                        actions.send_to_oldest_tab = Some(ds.idx);
                                    } else if will_tear_off && ds.idx < tabs.len() {
                                        actions.tear_off_tab = Some(ds.idx);
                                    } else if dx > 12.0 && !tab_rects.is_empty() && ds.idx < tabs.len() {
                                        let mut target = tabs.len() - 1;
                                        for (ri, r) in tab_rects.iter().enumerate() {
                                            if ds.cur_pos.x < r.center().x {
                                                target = ri;
                                                break;
                                            }
                                        }
                                        if target != ds.idx {
                                            actions.reorder_tab = Some((ds.idx, target));
                                        }
                                    }
                                    ui.ctx().data_mut(|d| d.remove::<TabDragState>(drag_id));
                                } else {
                                    ui.ctx().data_mut(|d| d.insert_temp(drag_id, ds));
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                    let fg_painter = ui.ctx().layer_painter(egui::LayerId::new(
                                        egui::Order::Tooltip,
                                        egui::Id::new("ufo_tab_drag_ghost"),
                                    ));
                                    if will_send_oldest || will_tear_off {
                                        let title = tabs
                                            .get(ds.idx)
                                            .map(|t| truncate_tab_title(t.title, 20))
                                            .unwrap_or_default();
                                        let ghost_text = if will_send_oldest {
                                            format!(
                                                "{} BACK TO OLDEST // {}",
                                                egui_phosphor::regular::ARROW_U_UP_LEFT,
                                                title.to_uppercase()
                                            )
                                        } else {
                                            format!(
                                                "{} NEW WINDOW // {}",
                                                egui_phosphor::regular::ARROW_SQUARE_OUT,
                                                title.to_uppercase()
                                            )
                                        };
                                        let ghost_rect = Rect::from_center_size(
                                            ds.cur_pos + Vec2::new(0.0, -20.0),
                                            Vec2::new(240.0, 30.0),
                                        );
                                        fg_painter.rect(
                                            ghost_rect,
                                            CornerRadius::same(15),
                                            p.accent,
                                            Stroke::new(1.5_f32, p.on_accent),
                                            StrokeKind::Inside,
                                        );
                                        fg_painter.text(
                                            ghost_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            ghost_text,
                                            egui::FontId::proportional(11.5),
                                            p.on_accent,
                                        );
                                    } else if dx > 8.0 && !tab_rects.is_empty() {
                                        // Draw crisp vertical insertion bar between tabs
                                        let mut bar_x = tab_rects.last().unwrap().right() + 3.0;
                                        let mut bar_top = tab_rects[0].top();
                                        let mut bar_bot = tab_rects[0].bottom();
                                        for r in &tab_rects {
                                            if ds.cur_pos.x < r.center().x {
                                                bar_x = r.left() - 3.0;
                                                bar_top = r.top();
                                                bar_bot = r.bottom();
                                                break;
                                            }
                                        }
                                        fg_painter.line_segment(
                                            [Pos2::new(bar_x, bar_top), Pos2::new(bar_x, bar_bot)],
                                            Stroke::new(2.5_f32, p.accent),
                                        );
                                    }
                                }
                            }

                            let max_off = (out.content_size.x - scroll_w).max(0.0);
                            let overflows = out.content_size.x > scroll_w + 2.0;
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(scroll_id.with("off"), out.state.offset.x);
                                d.insert_temp(scroll_id.with("max_off"), max_off);
                                d.insert_temp(scroll_id.with("overflow"), overflows);
                            });
                        },
                    );

                    // Optional right-pinned UNGROUP button when split view is active
                    if split_count >= 2 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let ungroup_lbl = format!(
                                "{} UNGROUP ({})",
                                egui_phosphor::regular::LINK_BREAK,
                                split_count
                            );
                            let ug_resp = pill_button(ui, &ungroup_lbl, true, p);
                            track_tooltip(&ug_resp, "SEPARATE ALL SPLIT TABS INTO SINGLE VIEW");
                            if ug_resp.clicked() {
                                actions.ungroup_all = true;
                            }
                        });
                    }
                });
            }
        });

    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    actions
}

fn accent_picker_pill(
    ui: &mut Ui,
    major: Color32,
    minor: Color32,
    open: bool,
    p: &Palette,
) -> egui::Response {
    let hex = color_to_hex(major);
    let desired = Vec2::new(116.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let border = if open || resp.hovered() {
            p.accent
        } else {
            p.border_strong
        };
        painter.rect(
            rect,
            CornerRadius::same(14),
            p.bg_surface,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        // Major swatch dot
        painter.circle_filled(Pos2::new(rect.left() + 14.0, rect.center().y), 6.0, major);
        // Minor swatch dot with subtle ring
        let minor_c = Pos2::new(rect.left() + 28.0, rect.center().y);
        painter.circle_filled(minor_c, 6.0, minor);
        painter.circle_stroke(minor_c, 6.0, Stroke::new(1.0_f32, p.border_strong));
        painter.text(
            Pos2::new(rect.left() + 41.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            hex,
            egui::FontId::monospace(11.0),
            p.text_primary,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}


fn unified_theme_pill(
    ui: &mut Ui,
    mode: ThemeMode,
    major: Color32,
    minor: Color32,
    active: bool,
    p: &Palette,
) -> Response {
    let mode_icon = match mode {
        ThemeMode::Dark => egui_phosphor::regular::MOON,
        ThemeMode::Light => egui_phosphor::regular::SUN,
    };
    let desired = Vec2::new(108.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let fill = if active {
        p.accent
    } else if resp.hovered() {
        p.bg_surface_alt
    } else {
        p.bg_surface
    };
    let fg = if active { p.on_accent } else { p.text_primary };
    let border = if active {
        p.accent
    } else if resp.hovered() {
        p.border_strong
    } else {
        p.border_subtle
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(13),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    // Two swatch dots (Major + Minor) + Sun/Moon icon right beside them + "THEME"
    let c1 = Pos2::new(rect.left() + 14.0, rect.center().y);
    let c2 = Pos2::new(rect.left() + 25.0, rect.center().y);
    ui.painter().circle_filled(c1, 5.0, major);
    ui.painter().circle_stroke(c1, 5.0, Stroke::new(1.0_f32, fg));
    ui.painter().circle_filled(c2, 5.0, minor);
    ui.painter().circle_stroke(c2, 5.0, Stroke::new(1.0_f32, fg));
    ui.painter().text(
        Pos2::new(rect.left() + 35.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        format!("{} THEME", mode_icon),
        FontId::proportional(11.0),
        fg,
    );
    resp
}

/// Floating Theme Color Picker panel supporting independent Dark/Light Major (Accent) and Minor (Canvas) colors.
pub fn render_color_picker_window(
    ctx: &egui::Context,
    open: &mut bool,
    theme_cfg: &mut ThemeConfig,
    color_slot: &mut ColorSlot,
    hex_buf: &mut String,
    system_fonts: &[crate::theme::SystemFontEntry],
    active_font_role: &mut crate::theme::FontRole,
    font_search: &mut String,
    p: &Palette,
) -> (bool, bool) {
    let mut changed = false;
    let mut fonts_changed = false;
    if !*open {
        return (false, false);
    }

    let mut close_clicked = false;
    let win_frame = egui::Frame::NONE
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.2_f32, p.border_strong))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(0));

    let default_x = (ctx.screen_rect().right() - 944.0).max(20.0);
    egui::Window::new("ufo_theme_fonts_window")
        .title_bar(false)
        .order(egui::Order::Foreground)
        .frame(win_frame)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(Pos2::new(default_x, 56.0))
        .show(ctx, |ui| {
            let total_win_w = 620.0;
            ui.set_min_width(total_win_w);
            ui.set_max_width(total_win_w);
            ui.spacing_mut().item_spacing.y = 0.0;

            // Custom full-bleed themed draggable header bar (exact width = total_win_w, zero inner border artifact)
            let (hdr_rect, hdr_resp) = ui.allocate_exact_size(Vec2::new(total_win_w, 36.0), Sense::hover());
            if hdr_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            ui.painter().rect_filled(
                hdr_rect,
                CornerRadius {
                    nw: 13,
                    ne: 13,
                    sw: 0,
                    se: 0,
                },
                p.bg_surface_alt,
            );
            ui.painter().line_segment(
                [Pos2::new(hdr_rect.left(), hdr_rect.bottom()), Pos2::new(hdr_rect.right(), hdr_rect.bottom())],
                Stroke::new(1.0_f32, p.border_subtle),
            );
            ui.painter().text(
                Pos2::new(hdr_rect.left() + 14.0, hdr_rect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{}  THEME & FONTS", egui_phosphor::regular::PALETTE),
                FontId::proportional(12.0),
                p.accent_text,
            );
            let close_rect = Rect::from_center_size(
                Pos2::new(hdr_rect.right() - 18.0, hdr_rect.center().y),
                Vec2::splat(24.0),
            );
            let close_r = ui.interact(close_rect, ui.id().with("ufo_theme_close"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if close_r.hovered() {
                ui.painter().circle_filled(close_rect.center(), 10.0, p.bg_surface);
            }
            ui.painter().text(
                close_rect.center(),
                egui::Align2::CENTER_CENTER,
                egui_phosphor::regular::X,
                FontId::proportional(13.0),
                p.text_primary,
            );
            if close_r.clicked() {
                close_clicked = true;
            }

            ui.spacing_mut().item_spacing.y = 4.0;
            egui::Frame::NONE
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(276.0);

            // Row 1: Dark / Light Mode
            ui.horizontal(|ui| {
                let dark_lbl = format!("{} DARK", egui_phosphor::regular::MOON);
                let light_lbl = format!("{} LIGHT", egui_phosphor::regular::SUN);
                if pill_button(ui, &dark_lbl, theme_cfg.mode == ThemeMode::Dark, p).clicked() {
                    theme_cfg.mode = ThemeMode::Dark;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                    changed = true;
                    fonts_changed = true;
                }
                if pill_button(ui, &light_lbl, theme_cfg.mode == ThemeMode::Light, p).clicked() {
                    theme_cfg.mode = ThemeMode::Light;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                    changed = true;
                    fonts_changed = true;
                }
            });

            ui.add_space(8.0);

            // Row 2: Major (Accent/Sidebar) vs Minor (Canvas/Background) selector
            ui.horizontal(|ui| {
                if pill_button(ui, "PRIMARY", *color_slot == ColorSlot::Major, p).clicked() {
                    *color_slot = ColorSlot::Major;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                }
                if pill_button(ui, "CANVAS", *color_slot == ColorSlot::Minor, p).clicked() {
                    *color_slot = ColorSlot::Minor;
                    *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                }
            });

            ui.add_space(10.0);
            let slot_caption = match (theme_cfg.mode, *color_slot) {
                (ThemeMode::Dark, ColorSlot::Major) => "DARK · PRIMARY COLOR (ACCENT & PANEL)",
                (ThemeMode::Dark, ColorSlot::Minor) => "DARK · CANVAS COLOR (BACKGROUND & SURFACE)",
                (ThemeMode::Light, ColorSlot::Major) => "LIGHT · PRIMARY COLOR (ACCENT & PANEL)",
                (ThemeMode::Light, ColorSlot::Minor) => "LIGHT · CANVAS COLOR (BACKGROUND & SURFACE)",
            };
            ui.label(
                egui::RichText::new(slot_caption)
                    .monospace()
                    .size(10.0)
                    .color(p.text_muted),
            );
            ui.add_space(6.0);

            let presets = match (theme_cfg.mode, *color_slot) {
                (_, ColorSlot::Major) => ACCENT_PRESETS,
                (ThemeMode::Dark, ColorSlot::Minor) => MINOR_DARK_PRESETS,
                (ThemeMode::Light, ColorSlot::Minor) => MINOR_LIGHT_PRESETS,
            };

            ui.horizontal_wrapped(|ui| {
                for (name, preset) in presets {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
                    let is_sel = theme_cfg.active_slot(*color_slot) == *preset;
                    ui.painter().circle_filled(rect.center(), 10.0, *preset);
                    ui.painter()
                        .circle_stroke(rect.center(), 10.0, Stroke::new(1.0_f32, p.border_strong));
                    if is_sel {
                        ui.painter().circle_stroke(
                            rect.center(),
                            11.5,
                            Stroke::new(2.0_f32, p.text_primary),
                        );
                    }
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    track_tooltip(&resp, name);
                    if resp.clicked() {
                        *theme_cfg.active_slot_mut(*color_slot) = *preset;
                        *hex_buf = color_to_hex(*preset);
                        changed = true;
                    }
                }
            });

            ui.add_space(10.0);

            let mut active = theme_cfg.active_slot(*color_slot);
            if color_picker::color_picker_color32(ui, &mut active, color_picker::Alpha::Opaque) {
                *theme_cfg.active_slot_mut(*color_slot) = active;
                *hex_buf = color_to_hex(active);
                changed = true;
            }

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("HEX")
                        .monospace()
                        .size(11.0)
                        .color(p.text_secondary),
                );
                let resp = styled_text_input(ui, hex_buf, "#C8FD01", 104.0, true, p);
                if resp.changed() {
                    if let Some(parsed) = parse_hex_color(hex_buf) {
                        *theme_cfg.active_slot_mut(*color_slot) = parsed;
                        changed = true;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pill_button(ui, "RESET", false, p).clicked() {
                        match (theme_cfg.mode, *color_slot) {
                            (ThemeMode::Dark, ColorSlot::Major) => {
                                theme_cfg.dark_major = DEFAULT_DARK_MAJOR
                            }
                            (ThemeMode::Dark, ColorSlot::Minor) => {
                                theme_cfg.dark_minor = DEFAULT_DARK_MINOR
                            }
                            (ThemeMode::Light, ColorSlot::Major) => {
                                theme_cfg.light_major = DEFAULT_LIGHT_MAJOR
                            }
                            (ThemeMode::Light, ColorSlot::Minor) => {
                                theme_cfg.light_minor = DEFAULT_LIGHT_MINOR
                            }
                        }
                        *hex_buf = color_to_hex(theme_cfg.active_slot(*color_slot));
                        changed = true;
                    }
                });
            });

                });
                ui.add_space(10.0);
                let (vsep, _) = ui.allocate_exact_size(Vec2::new(1.0, 396.0), Sense::hover());
                ui.painter().rect_filled(vsep, CornerRadius::ZERO, p.border_subtle);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.set_width(268.0);

            let mode_tag = match theme_cfg.mode {
                ThemeMode::Dark => "DARK MODE",
                ThemeMode::Light => "LIGHT MODE",
            };
            ui.label(
                egui::RichText::new(format!("TYPOGRAPHY · {} FONTS", mode_tag))
                    .monospace()
                    .size(10.0)
                    .color(p.text_muted),
            );
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                for (role, lbl) in [
                    (crate::theme::FontRole::Display, "DISPLAY"),
                    (crate::theme::FontRole::Body, "BODY"),
                    (crate::theme::FontRole::Coding, "CODING"),
                ] {
                    if pill_button(ui, lbl, *active_font_role == role, p).clicked() {
                        *active_font_role = role;
                    }
                }
            });

            ui.add_space(6.0);
            let def_name = match *active_font_role {
                crate::theme::FontRole::Display => "Default (Syne / Zen Dots)",
                crate::theme::FontRole::Body => "Default (Space Grotesk)",
                crate::theme::FontRole::Coding => "Default (Roboto Mono)",
            };
            let cur_owned = theme_cfg.active_font_path(*active_font_role).map(|s| s.to_string());
            let cur_lbl = crate::theme::font_label_for_path(cur_owned.as_deref(), def_name);
            let is_default_font = cur_owned.is_none();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("ACTIVE: {}", cur_lbl))
                        .monospace()
                        .size(10.0)
                        .color(p.accent_text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pill_button(ui, "DEFAULT", is_default_font, p).clicked() {
                        *theme_cfg.active_font_path_mut(*active_font_role) = None;
                        changed = true;
                        fonts_changed = true;
                    }
                });
            });

            ui.add_space(4.0);
            crate::theme::pill_search_bar(ui, font_search, "Search installed fonts...", ui.available_width(), false, p);
            ui.add_space(4.0);

            let fq = font_search.trim().to_ascii_lowercase();
            egui::Frame::NONE
                .fill(p.bg_canvas)
                .stroke(Stroke::new(1.0_f32, p.border_subtle))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    if system_fonts.is_empty() {
                        ui.label(
                            egui::RichText::new("No .ttf/.otf system fonts found")
                                .monospace()
                                .size(10.0)
                                .color(p.text_muted),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("ufo_sys_font_list")
                            .max_height(288.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut shown = 0usize;
                                for f in system_fonts {
                                    if !fq.is_empty() && !f.name.to_ascii_lowercase().contains(&fq) {
                                        continue;
                                    }
                                    let path_str = f.path.to_string_lossy().to_string();
                                    let is_cur = cur_owned.as_deref() == Some(path_str.as_str());
                                    let resp = ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(&f.name)
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(if is_cur { p.on_accent } else { p.text_primary }),
                                            )
                                            .fill(if is_cur { p.accent } else { Color32::TRANSPARENT })
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(ui.available_width(), 20.0)),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand);
                                    if resp.clicked() {
                                        *theme_cfg.active_font_path_mut(*active_font_role) = Some(path_str);
                                        changed = true;
                                        fonts_changed = true;
                                    }
                                    shown += 1;
                                    if shown >= 150 {
                                        break;
                                    }
                                }
                            });
                    }
                });
                });
            });
            });
        });

    if close_clicked {
        *open = false;
    }

    (changed, fonts_changed)
}

/// Bottom viewer status & controls bar (shown when viewing an open file).
#[allow(clippy::too_many_arguments)]
pub fn render_bottom_bar(
    ui: &mut Ui,
    meta: &FileMetadata,
    format: &FileFormat,
    text_content: Option<&str>,
    opts: &mut TextViewOptions,
    search_open: &mut bool,
    focus_search: &mut bool,
    copied_feedback: &mut f32,
    saved_feedback: f32,
    p: &Palette,
) -> bool {
    let mut resave_clicked = false;
    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            if *search_open {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} FIND",
                            egui_phosphor::regular::MAGNIFYING_GLASS
                        ))
                        .monospace()
                        .size(11.0)
                        .color(p.accent_text)
                        .strong(),
                    );
                    let resp = crate::theme::pill_search_bar(
                        ui,
                        &mut opts.search_query,
                        "Search text in document...",
                        290.0,
                        false,
                        p,
                    );
                    if *focus_search {
                        resp.request_focus();
                        *focus_search = false;
                    }
                    if let Some(txt) = text_content {
                        let hits = count_search_matches(txt, &opts.search_query);
                        ui.label(
                            egui::RichText::new(format!("{} MATCHES", hits))
                                .monospace()
                                .size(11.0)
                                .color(p.text_secondary),
                        );
                    }
                    if pill_button(ui, "CLEAR", false, p).clicked() {
                        opts.search_query.clear();
                    }
                    if pill_button(ui, egui_phosphor::regular::X, false, p).clicked() {
                        *search_open = false;
                        opts.search_query.clear();
                    }
                });
                ui.add_space(6.0);
            }

            let is_text_file = matches!(format, FileFormat::Text { .. });
            ui.horizontal(|ui| {
                if is_text_file {
                    badge_pill(
                        ui,
                        &format!("{} LINES", format_number(meta.line_count)),
                        p,
                    );
                    badge_pill(ui, &meta.encoding.to_uppercase(), p);
                    badge_pill(ui, &meta.line_endings, p);
                    if let FileFormat::Text { kind, .. } = format {
                        badge_pill(ui, kind.short_badge(), p);
                    }
                } else {
                    badge_pill(ui, &format.language_label(), p);
                    badge_pill(ui, &meta.encoding.to_uppercase(), p);
                    badge_pill(ui, &meta.size_human, p);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_label = if saved_feedback > 0.0 {
                        format!("{} SAVED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK)
                    };
                    let r = pill_button(ui, &save_label, saved_feedback > 0.0, p);
                    track_tooltip(&r, "RE-SAVE / EXPORT FILE (CTRL+S)");
                    if r.clicked() {
                        resave_clicked = true;
                    }

                    if is_text_file {
                        let copy_label = if *copied_feedback > 0.0 {
                            format!("{} COPIED", egui_phosphor::regular::CHECK)
                        } else {
                            format!("{} COPY", egui_phosphor::regular::COPY)
                        };
                        let r = pill_button(ui, &copy_label, *copied_feedback > 0.0, p);
                        track_tooltip(&r, "COPY ALL TEXT TO CLIPBOARD");
                        if r.clicked() {
                            if let Some(txt) = text_content {
                                ui.ctx().copy_text(txt.to_string());
                                *copied_feedback = 1.6;
                            }
                        }

                        let find_label = format!("{} FIND", egui_phosphor::regular::MAGNIFYING_GLASS);
                        let r = pill_button(ui, &find_label, *search_open, p);
                        track_tooltip(&r, "SEARCH IN FILE (CTRL+F)");
                        if r.clicked() {
                            *search_open = !*search_open;
                            if *search_open {
                                *focus_search = true;
                            }
                        }

                        let r_up = pill_button(ui, "A+", false, p);
                        track_tooltip(&r_up, "INCREASE FONT SIZE");
                        if r_up.clicked() {
                            opts.font_size = (opts.font_size + 1.5).min(28.0);
                        }
                        let r_dn = pill_button(ui, "A-", false, p);
                        track_tooltip(&r_dn, "DECREASE FONT SIZE");
                        if r_dn.clicked() {
                            opts.font_size = (opts.font_size - 1.5).max(10.0);
                        }

                        let wrap_resp = pill_toggle(ui, "WRAP", &mut opts.wrap, p);
                        track_tooltip(&wrap_resp, if opts.wrap { "WORD WRAP: ON" } else { "WORD WRAP: OFF" });
                    }

                    if let FileFormat::Text { kind, .. } = format {
                        if kind.has_rich_view() {
                            let label = if opts.show_raw_source {
                                format!("{} SOURCE", egui_phosphor::regular::CODE)
                            } else {
                                format!("{} RENDERED", egui_phosphor::regular::EYE)
                            };
                            let r = pill_button(ui, &label, !opts.show_raw_source, p);
                            track_tooltip(&r, "SWITCH RENDERED / RAW SOURCE");
                            if r.clicked() {
                                opts.show_raw_source = !opts.show_raw_source;
                            }
                        }
                    }

                    let _ = Color32::TRANSPARENT;
                });
            });
        });

    resave_clicked
}

/// Bottom viewer status & controls bar for open Image files (Zoom, Rotate, Grid, 3D View, Animation, Re-Save).
pub fn render_image_bottom_bar(
    ui: &mut Ui,
    img: &LoadedImage,
    opts: &mut ImageViewOptions,
    saved_feedback: f32,
    p: &Palette,
) -> bool {
    let mut resave_clicked = false;

    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(ui, &format!("{} × {}", img.width, img.height), p);
                badge_pill(ui, img.kind.short_badge(), p);
                if opts.is_3d_view {
                    badge_pill(ui, "3D SPHERE", p);
                } else {
                    badge_pill(ui, &format!("{:.0}%", opts.zoom * 100.0), p);
                }

                // Live hover pixel inspector swatch + coordinates + hex
                if let Some((px, py, [r, g, b, a])) = opts.hover_pixel {
                    let (sw_rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(
                        sw_rect,
                        CornerRadius::same(3),
                        Color32::from_rgba_unmultiplied(r, g, b, a),
                    );
                    ui.painter().rect_stroke(
                        sw_rect,
                        CornerRadius::same(3),
                        Stroke::new(1.0_f32, p.border_strong),
                        StrokeKind::Inside,
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{},{} #{:02X}{:02X}{:02X}",
                            px, py, r, g, b
                        ))
                        .monospace()
                        .size(10.5)
                        .color(p.text_secondary),
                    );
                }

                // Animated GIF / WebP playback controls
                if img.is_animated() {
                    ui.add_space(6.0);
                    let play_icon = if opts.playing {
                        egui_phosphor::regular::PAUSE
                    } else {
                        egui_phosphor::regular::PLAY
                    };
                    let r = pill_button(ui, play_icon, opts.playing, p);
                    track_tooltip(&r, if opts.playing { "PAUSE ANIMATION" } else { "PLAY ANIMATION" });
                    if r.clicked() {
                        opts.playing = !opts.playing;
                    }
                    let r = pill_button(ui, egui_phosphor::regular::SKIP_BACK, false, p);
                    track_tooltip(&r, "PREVIOUS FRAME");
                    if r.clicked() {
                        opts.playing = false;
                        opts.current_frame = if opts.current_frame == 0 {
                            img.frames.len() - 1
                        } else {
                            opts.current_frame - 1
                        };
                        opts.texture_dirty = true;
                    }
                    let r = pill_button(ui, egui_phosphor::regular::SKIP_FORWARD, false, p);
                    track_tooltip(&r, "NEXT FRAME");
                    if r.clicked() {
                        opts.playing = false;
                        opts.current_frame = (opts.current_frame + 1) % img.frames.len();
                        opts.texture_dirty = true;
                    }
                    badge_pill(
                        ui,
                        &format!("{}/{}", opts.current_frame + 1, img.frames.len()),
                        p,
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_label = if saved_feedback > 0.0 {
                        format!("{} SAVED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK)
                    };
                    let r = pill_button(ui, &save_label, saved_feedback > 0.0, p);
                    track_tooltip(&r, "RE-SAVE / CONVERT IMAGE (CTRL+S)");
                    if r.clicked() {
                        resave_clicked = true;
                    }

                    let view3d_label = format!("{} 3D", egui_phosphor::regular::GLOBE);
                    let r = pill_button(ui, &view3d_label, opts.is_3d_view, p);
                    track_tooltip(&r, "3D EQUIRECTANGULAR SPHERE VIEW");
                    if r.clicked() {
                        opts.is_3d_view = !opts.is_3d_view;
                        if opts.is_3d_view {
                            opts.sphere_dirty = true;
                        }
                    }

                    if !opts.is_3d_view {
                        let r = pill_button(ui, egui_phosphor::regular::ARROW_CLOCKWISE, false, p);
                        track_tooltip(&r, "ROTATE 90° CLOCKWISE");
                        if r.clicked() {
                            opts.rotation_steps = (opts.rotation_steps + 1) % 4;
                            opts.texture_dirty = true;
                        }

                        if img.has_alpha {
                            let gr = pill_toggle(ui, "GRID", &mut opts.checkerboard, p);
                            track_tooltip(&gr, if opts.checkerboard { "TRANSPARENCY GRID: ON" } else { "TRANSPARENCY GRID: OFF" });
                        }

                        let zp = pill_button(ui, "+", false, p);
                        track_tooltip(&zp, "ZOOM IN");
                        if zp.clicked() {
                            opts.set_zoom_target(opts.zoom_spring.target * 1.25);
                        }
                        let zm = pill_button(ui, "-", false, p);
                        track_tooltip(&zm, "ZOOM OUT");
                        if zm.clicked() {
                            opts.set_zoom_target(opts.zoom_spring.target / 1.25);
                        }
                        let z100 = pill_button(
                            ui,
                            "100%",
                            opts.scale_mode == ImageScaleMode::Free && (opts.zoom - 1.0).abs() < 0.02,
                            p,
                        );
                        track_tooltip(&z100, "ACTUAL SIZE (100%)");
                        if z100.clicked() {
                            opts.set_zoom_target(1.0);
                            opts.pan_spring.set_target(Vec2::ZERO);
                        }
                        let fill_resp = pill_button(ui, "FILL", opts.scale_mode == ImageScaleMode::Fill, p);
                        track_tooltip(&fill_resp, "FILL VIEWPORT");
                        if fill_resp.clicked() {
                            opts.set_fill();
                        }
                        let fit_resp = pill_button(ui, "FIT", opts.scale_mode == ImageScaleMode::Fit, p);
                        track_tooltip(&fit_resp, "FIT TO VIEWPORT");
                        if fit_resp.clicked() {
                            opts.set_fit();
                        }
                    }
                });
            });
        });

    resave_clicked
}


/// Bottom viewer status & controls bar for Excel / ODS Spreadsheets (Zoom, Themed/Original, Re-Save).
pub fn render_spreadsheet_bottom_bar(
    ui: &mut Ui,
    state: &mut crate::viewers::data_viewer::DataViewerState,
    saved_feedback: f32,
    p: &Palette,
) -> bool {
    let mut resave_clicked = false;
    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(sheet) = state.sheets.get(state.active_sheet) {
                    badge_pill(ui, &sheet.name.to_uppercase(), p);
                    badge_pill(
                        ui,
                        &format!("{} × {}", sheet.rows.len(), sheet.num_cols),
                        p,
                    );
                }
                badge_pill(ui, &format!("{}%", (state.zoom * 100.0).round() as i32), p);
                badge_pill(
                    ui,
                    if state.themed_sheet { "THEMED" } else { "ORIGINAL" },
                    p,
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_label = if saved_feedback > 0.0 {
                        format!("{} SAVED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK)
                    };
                    let r = pill_button(ui, &save_label, saved_feedback > 0.0, p);
                    track_tooltip(&r, "RE-SAVE / EXPORT SPREADSHEET (CTRL+S)");
                    if r.clicked() {
                        resave_clicked = true;
                    }

                    let orig_r = pill_button(ui, "ORIGINAL", !state.themed_sheet, p);
                    track_tooltip(&orig_r, "ORIGINAL SPREADSHEET PAPER & EXCEL COLORS");
                    if orig_r.clicked() {
                        state.themed_sheet = false;
                    }

                    let themed_lbl = format!("{} THEMED", egui_phosphor::regular::PALETTE);
                    let themed_r = pill_button(ui, &themed_lbl, state.themed_sheet, p);
                    track_tooltip(&themed_r, "ADAPTIVE UFO THEME SPREADSHEET MODE");
                    if themed_r.clicked() {
                        state.themed_sheet = true;
                    }

                    let zp = pill_button(ui, "+", false, p);
                    track_tooltip(&zp, "ZOOM IN");
                    if zp.clicked() {
                        state.zoom = (state.zoom + 0.1).min(2.0);
                    }
                    let z_lbl = format!("{}%", (state.zoom * 100.0).round() as i32);
                    let z100 = pill_button(ui, &z_lbl, (state.zoom - 1.0).abs() < 0.02, p);
                    track_tooltip(&z100, "RESET ZOOM (100%)");
                    if z100.clicked() {
                        state.zoom = 1.0;
                    }
                    let zm = pill_button(ui, "-", false, p);
                    track_tooltip(&zm, "ZOOM OUT");
                    if zm.clicked() {
                        state.zoom = (state.zoom - 0.1).max(0.5);
                    }
                });
            });
        });

    resave_clicked
}

/// Bottom viewer status & controls bar for open PDF documents (Page Nav, Zoom, Themed Filter, Re-Save).
pub fn render_pdf_bottom_bar(
    ui: &mut Ui,
    doc: &LoadedPdf,
    opts: &mut PdfViewOptions,
    saved_feedback: f32,
    doc_badge: &str,
    p: &Palette,
) -> bool {
    let mut resave_clicked = false;

    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                badge_pill(
                    ui,
                    &format!("PAGE {} / {}", opts.current_page + 1, doc.page_count.max(1)),
                    p,
                );
                badge_pill(ui, doc_badge, p);
                badge_pill(ui, &format!("{:.0}%", opts.zoom * 100.0), p);
                if opts.filter != PdfColorFilter::Original {
                    badge_pill(ui, opts.filter.label(), p);
                }

                ui.add_space(6.0);
                let prev_r = pill_button(ui, egui_phosphor::regular::CARET_LEFT, false, p);
                track_tooltip(&prev_r, "PREVIOUS PAGE (LEFT ARROW)");
                if prev_r.clicked() && opts.current_page > 0 {
                    opts.current_page -= 1;
                    opts.page_dirty = true;
                }
                let next_r = pill_button(ui, egui_phosphor::regular::CARET_RIGHT, false, p);
                track_tooltip(&next_r, "NEXT PAGE (RIGHT ARROW)");
                if next_r.clicked() && opts.current_page + 1 < doc.page_count {
                    opts.current_page += 1;
                    opts.page_dirty = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_label = if saved_feedback > 0.0 {
                        format!("{} SAVED", egui_phosphor::regular::CHECK)
                    } else {
                        format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK)
                    };
                    let r = pill_button(ui, &save_label, saved_feedback > 0.0, p);
                    track_tooltip(&r, "RE-SAVE / EXPORT PAGE OR PDF (CTRL+S)");
                    if r.clicked() {
                        resave_clicked = true;
                    }

                    // Themed color filter toggle pills (DUOTONE / THEMED / ORIGINAL)
                    let duotone_lbl = format!("{} DUOTONE", egui_phosphor::regular::SWATCHES);
                    let r = pill_button(ui, &duotone_lbl, opts.filter == PdfColorFilter::Duotone, p);
                    track_tooltip(&r, "MONOCHROME DUOTONE THEME FILTER");
                    if r.clicked() {
                        opts.filter = if opts.filter == PdfColorFilter::Duotone {
                            PdfColorFilter::Original
                        } else {
                            PdfColorFilter::Duotone
                        };
                        opts.filter_dirty = true;
                    }

                    let themed_lbl = format!("{} THEMED", egui_phosphor::regular::PALETTE);
                    let r = pill_button(ui, &themed_lbl, opts.filter == PdfColorFilter::Themed, p);
                    track_tooltip(&r, "ADAPTIVE THEME COLOR FILTER");
                    if r.clicked() {
                        opts.filter = if opts.filter == PdfColorFilter::Themed {
                            PdfColorFilter::Original
                        } else {
                            PdfColorFilter::Themed
                        };
                        opts.filter_dirty = true;
                    }

                    let zp = pill_button(ui, "+", false, p);
                    track_tooltip(&zp, "ZOOM IN");
                    if zp.clicked() {
                        opts.set_zoom_target(opts.zoom_spring.target * 1.25);
                    }
                    let zm = pill_button(ui, "-", false, p);
                    track_tooltip(&zm, "ZOOM OUT");
                    if zm.clicked() {
                        opts.set_zoom_target(opts.zoom_spring.target / 1.25);
                    }
                    let z100 = pill_button(
                        ui,
                        "100%",
                        opts.scale_mode == PdfScaleMode::Free && (opts.zoom - 1.0).abs() < 0.02,
                        p,
                    );
                    track_tooltip(&z100, "ACTUAL SIZE (100%)");
                    if z100.clicked() {
                        opts.set_zoom_target(1.0);
                        opts.pan_spring.set_target(Vec2::ZERO);
                    }
                    let fill_resp = pill_button(ui, "FILL", opts.scale_mode == PdfScaleMode::Fill, p);
                    track_tooltip(&fill_resp, "FILL VIEWPORT");
                    if fill_resp.clicked() {
                        opts.set_fill();
                    }
                    let fit_resp = pill_button(ui, "FIT", opts.scale_mode == PdfScaleMode::Fit, p);
                    track_tooltip(&fit_resp, "FIT PAGE");
                    if fit_resp.clicked() {
                        opts.set_fit();
                    }
                });
            });
        });

    resave_clicked
}

fn truncate_path(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let tail: String = path.chars().skip(count - keep).collect();
    format!("...{}", tail)
}


fn truncate_tab_title(title: &str, max_chars: usize) -> String {
    let chars: Vec<char> = title.chars().collect();
    if chars.len() <= max_chars {
        title.to_string()
    } else {
        let mut s: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        s.push('…');
        s
    }
}

pub struct Model3DBottomBarActions {
    pub resave_file: bool,
}

/// Bottom status & control bar for 3D Models, Animations, and Full-Color Gaussian Splats.
pub fn render_model3d_bottom_bar(
    ui: &mut Ui,
    model: &LoadedModel3D,
    opts: &mut Model3DViewOptions,
    p: &Palette,
) -> Model3DBottomBarActions {
    let mut actions = Model3DBottomBarActions { resave_file: false };

    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if model.is_gaussian_splat() {
                    badge_pill(
                        ui,
                        &format!("{} SPLATS", format_number(model.splats.len())),
                        p,
                    );
                } else {
                    badge_pill(
                        ui,
                        &format!("{} VERTS", format_number(model.total_vertices())),
                        p,
                    );
                    badge_pill(
                        ui,
                        &format!("{} TRIS", format_number(model.total_triangles())),
                        p,
                    );
                }
                if model.has_skeleton() {
                    badge_pill(ui, &format!("{} BONES", model.bone_count()), p);
                }
                if !model.animations.is_empty() {
                    badge_pill(ui, &format!("{} ANIMS", model.animations.len()), p);
                }
                badge_pill(ui, model.kind.short_badge(), p);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_lbl = format!("{} RE-SAVE", egui_phosphor::regular::FLOPPY_DISK);
                    let save_resp = pill_button(ui, &save_lbl, false, p);
                    track_tooltip(&save_resp, "RE-SAVE / EXPORT FILE");
                    if save_resp.clicked() {
                        actions.resave_file = true;
                    }

                    let rst_resp = pill_button(ui, "RESET", false, p);
                    track_tooltip(&rst_resp, "RESET 3D CAMERA");
                    if rst_resp.clicked() {
                        opts.reset_view();
                        ui.ctx().request_repaint();
                    }

                    let proj_resp = pill_button(
                        ui,
                        if opts.orthographic { "ORTHO" } else { "PERSP" },
                        opts.orthographic,
                        p,
                    );
                    track_tooltip(&proj_resp, "TOGGLE ORTHOGRAPHIC / PERSPECTIVE");
                    if proj_resp.clicked() {
                        opts.orthographic = !opts.orthographic;
                        opts.dirty = true;
                        ui.ctx().request_repaint();
                    }

                    let grid_resp = pill_toggle(ui, "GRID", &mut opts.show_grid, p);
                    track_tooltip(&grid_resp, "TOGGLE 3D FLOOR GRID");
                    if grid_resp.changed() {
                        opts.dirty = true;
                        ui.ctx().request_repaint();
                    }

                    if !model.nodes.is_empty() {
                        let sk_resp = pill_toggle(ui, "SKELETON", &mut opts.show_skeleton, p);
                        track_tooltip(&sk_resp, "OVERLAY 3D SKELETON ON MESH");
                        if sk_resp.changed() {
                            opts.dirty = true;
                            ui.ctx().request_repaint();
                        }
                    }

                    if model.kind == crate::detector::Model3DKind::Step {
                        let is_surf = opts.step_algo == crate::viewers::model3d_viewer::StepMeshAlgorithm::SurfaceBased;
                        let s_resp = pill_button(ui, "SURFACE BASED", is_surf, p);
                        track_tooltip(&s_resp, "Renders each CAD surface individually as high-res trimmed NURBS with crisp seam edges (color & transparency supported)");
                        if s_resp.clicked() && !is_surf {
                            opts.step_redecode_requested =
                                Some(crate::viewers::model3d_viewer::StepMeshAlgorithm::SurfaceBased);
                            ui.ctx().request_repaint();
                        }
                        let is_mod = opts.step_algo == crate::viewers::model3d_viewer::StepMeshAlgorithm::ModelBased;
                        let m_resp = pill_button(ui, "MODEL BASED", is_mod, p);
                        track_tooltip(
                            &m_resp,
                            "Welds faces into a closed, watertight triangular solid mesh for fast viewing (color & transparency supported)",
                        );
                        if m_resp.clicked() && !is_mod {
                            opts.step_redecode_requested =
                                Some(crate::viewers::model3d_viewer::StepMeshAlgorithm::ModelBased);
                            ui.ctx().request_repaint();
                        }
                    }

                    if !model.animations.is_empty() {
                        let play_lbl = if opts.anim_playing {
                            format!("{} PAUSE", egui_phosphor::regular::PAUSE)
                        } else {
                            format!("{} PLAY", egui_phosphor::regular::PLAY)
                        };
                        let play_resp = pill_button(ui, &play_lbl, opts.anim_playing, p);
                        track_tooltip(&play_resp, "PLAY / PAUSE ACTIVE ANIMATION");
                        if play_resp.clicked() {
                            opts.anim_playing = !opts.anim_playing;
                            ui.ctx().request_repaint();
                        }
                    }

                    // Quick shading cycle pill
                    let sh_lbl = format!("{} {}", egui_phosphor::regular::CUBE, opts.shading.label());
                    let sh_resp = pill_button(ui, &sh_lbl, false, p);
                    track_tooltip(&sh_resp, "CYCLE SHADING MODE (TEXTURED / SOLID / WIRE / X-RAY / POINTS / SKELETON)");
                    if sh_resp.clicked() {
                        let cur = ShadingMode::ALL
                            .iter()
                            .position(|&s| s == opts.shading)
                            .unwrap_or(0);
                        opts.shading = ShadingMode::ALL[(cur + 1) % ShadingMode::ALL.len()];
                        opts.dirty = true;
                        ui.ctx().request_repaint();
                    }
                });
            });
        });

    actions
}


/// Custom sleek 2D capsule/stadium-handle slider (zero fill bleed past handle + live tooltip).
fn render_capsule_volume_slider(ui: &mut Ui, val: &mut f32, p: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(88.0, 20.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let mut changed = false;
    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let nv = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            if (*val - nv).abs() > 0.001 {
                *val = nv;
                changed = true;
            }
        }
    }
    let pct = (*val * 100.0).round() as i32;
    track_tooltip(&resp, &format!("VOLUME {}%", pct));

    let active = resp.hovered() || resp.dragged();
    crate::theme::paint_morphing_stadium_bar(
        ui,
        resp.id.with("vol_morph"),
        rect,
        val.clamp(0.0, 1.0),
        active,
        p.accent,
        if resp.dragged() { p.accent } else { p.text_primary },
        p.bg_canvas,
        p.bg_surface,
        p.border_subtle,
        true,
    );
    changed
}

/// Bottom music transport & controls bar for open Audio files.
pub fn render_audio_bottom_bar(
    ui: &mut Ui,
    player: &mut AudioPlayer,
    p: &Palette,
) {
    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Transport controls on left
                let prev_r = pill_button(ui, egui_phosphor::regular::SKIP_BACK, false, p);
                track_tooltip(&prev_r, "PREVIOUS TRACK");
                if prev_r.clicked() {
                    player.prev_track();
                }

                let play_lbl = if player.playing {
                    format!("{} PAUSE", egui_phosphor::regular::PAUSE)
                } else {
                    format!("{} PLAY", egui_phosphor::regular::PLAY)
                };
                let play_r = pill_button(ui, &play_lbl, player.playing, p);
                track_tooltip(&play_r, "PLAY / PAUSE (SPACE)");
                if play_r.clicked() {
                    player.toggle_play();
                }

                let next_r = pill_button(ui, egui_phosphor::regular::SKIP_FORWARD, false, p);
                track_tooltip(&next_r, "NEXT TRACK");
                if next_r.clicked() {
                    player.next_track();
                }

                ui.add_space(6.0);
                badge_pill(
                    ui,
                    &format!(
                        "{} / {}",
                        format_timecode(player.position_secs),
                        format_timecode(player.info.duration_secs)
                    ),
                    p,
                );
                if player.playlist.len() > 1 {
                    badge_pill(
                        ui,
                        &format!("TRACK {}/{}", player.playlist_idx + 1, player.playlist.len()),
                        p,
                    );
                }

                // Right side: Volume, Mute, Speed, Loop, Shuffle, Visualizer style
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let viz_r = pill_button(ui, player.viz_style.label(), false, p);
                    track_tooltip(&viz_r, "CYCLE VISUALIZER STYLE (SPECTRUM / WAVEFORM / DUAL)");
                    if viz_r.clicked() {
                        player.viz_style = player.viz_style.next();
                    }

                    let loop_r = pill_button(
                        ui,
                        player.loop_mode.label(),
                        player.loop_mode != crate::viewers::audio_viewer::LoopMode::Off,
                        p,
                    );
                    track_tooltip(&loop_r, "CYCLE LOOP MODE");
                    if loop_r.clicked() {
                        player.loop_mode = player.loop_mode.next();
                        player.loop_mode.save();
                    }

                    let shuf_r = pill_button(
                        ui,
                        egui_phosphor::regular::SHUFFLE,
                        player.shuffle,
                        p,
                    );
                    track_tooltip(&shuf_r, "TOGGLE SHUFFLE");
                    if shuf_r.clicked() {
                        player.shuffle = !player.shuffle;
                    }

                    let spd_lbl = format!("{:.2}x", player.speed);
                    let spd_r = pill_button(ui, &spd_lbl, (player.speed - 1.0).abs() > 0.01, p);
                    track_tooltip(&spd_r, "CYCLE PLAYBACK SPEED");
                    if spd_r.clicked() {
                        player.speed = match (player.speed * 100.0).round() as i32 {
                            50 => 0.75,
                            75 => 1.0,
                            100 => 1.25,
                            125 => 1.5,
                            150 => 2.0,
                            _ => 0.5,
                        };
                        player.apply_speed();
                    }

                    if render_capsule_volume_slider(ui, &mut player.volume, p) {
                        player.muted = false;
                        player.apply_volume();
                    }
                    let mute_icon = if player.muted || player.volume < 0.01 {
                        egui_phosphor::regular::SPEAKER_SLASH
                    } else {
                        egui_phosphor::regular::SPEAKER_HIGH
                    };
                    let mute_r = pill_button(ui, mute_icon, player.muted, p);
                    track_tooltip(&mute_r, "MUTE / UNMUTE (M)");
                    if mute_r.clicked() {
                        player.muted = !player.muted;
                        player.apply_volume();
                    }
                });
            });
        });
}

/// Bottom cinema transport & CRT filter bar for open Video / Movie files.
pub fn render_video_bottom_bar(
    ui: &mut Ui,
    player: &mut VideoPlayer,
    p: &Palette,
) {
    let (line_rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line_rect, CornerRadius::ZERO, p.border_subtle);

    egui::Frame::new()
        .fill(p.bg_canvas)
        .inner_margin(Margin::symmetric(20, 8))
        .show(ui, |ui| {
            // Sleek zero-lag movie seekbar: recessed pill-groove + accent fill + dark ringed circular thumb
            let scrub_w = ui.available_width().max(120.0);
            let (scrub_rect, scrub_resp) =
                ui.allocate_exact_size(Vec2::new(scrub_w, 18.0), Sense::click_and_drag());
            let scrub_resp = scrub_resp.on_hover_cursor(CursorIcon::PointingHand);
            let dur = player.info.duration_secs.max(0.01);

            if scrub_resp.dragged() {
                if let Some(pos) = scrub_resp.interact_pointer_pos() {
                    let nf = ((pos.x - scrub_rect.left()) / scrub_rect.width()).clamp(0.0, 1.0);
                    player.scrub_preview_secs = Some(nf as f64 * dur);
                }
            } else if scrub_resp.drag_stopped() {
                if let Some(target) = player.scrub_preview_secs.take() {
                    player.seek_to(target);
                }
            } else if scrub_resp.clicked() {
                if let Some(pos) = scrub_resp.interact_pointer_pos() {
                    let nf = ((pos.x - scrub_rect.left()) / scrub_rect.width()).clamp(0.0, 1.0);
                    player.scrub_preview_secs = None;
                    player.seek_to(nf as f64 * dur);
                }
            }

            let shown_secs = player.scrub_preview_secs.unwrap_or(player.position_secs);
            let frac = (shown_secs / dur).clamp(0.0, 1.0) as f32;
            let active_scrub = scrub_resp.hovered() || scrub_resp.dragged();

            if let Some(hp) = scrub_resp.hover_pos() {
                let hf = ((hp.x - scrub_rect.left()) / scrub_rect.width()).clamp(0.0, 1.0);
                let hover_tc = format_timecode(hf as f64 * dur);
                track_tooltip(&scrub_resp, &format!("SEEK TO {}", hover_tc));
            } else {
                track_tooltip(&scrub_resp, "CLICK OR DRAG TO SEEK VIDEO");
            }

            crate::theme::paint_morphing_stadium_bar(
                ui,
                egui::Id::new(("ufo_vid_bot_thumb", ui.id())),
                scrub_rect,
                frac,
                active_scrub,
                p.accent,
                if scrub_resp.dragged() { p.accent } else { p.text_primary },
                p.bg_canvas,
                p.bg_surface,
                p.border_subtle,
                false,
            );

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if player.playlist.len() > 1 {
                    let prev_r = pill_button(ui, egui_phosphor::regular::SKIP_BACK, false, p);
                    track_tooltip(&prev_r, "PREVIOUS VIDEO");
                    if prev_r.clicked() {
                        player.prev_video();
                    }
                }

                let play_lbl = if player.playing {
                    format!("{} PAUSE", egui_phosphor::regular::PAUSE)
                } else {
                    format!("{} PLAY", egui_phosphor::regular::PLAY)
                };
                let play_r = pill_button(ui, &play_lbl, player.playing, p);
                track_tooltip(&play_r, "PLAY / PAUSE (SPACE)");
                if play_r.clicked() {
                    player.toggle_play();
                }

                if player.playlist.len() > 1 {
                    let next_r = pill_button(ui, egui_phosphor::regular::SKIP_FORWARD, false, p);
                    track_tooltip(&next_r, "NEXT VIDEO");
                    if next_r.clicked() {
                        player.next_video();
                    }
                }

                ui.add_space(4.0);
                badge_pill(
                    ui,
                    &format!(
                        "{} / {}",
                        format_timecode(player.position_secs),
                        format_timecode(player.info.duration_secs)
                    ),
                    p,
                );
                badge_pill(ui, &format!("{}x{}", player.info.width, player.info.height), p);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Dedicated CCTV Surveillance Filter toggle pill right beside CRT!
                    let cctv_on = player.crt.mode == CrtMode::Cctv;
                    let cctv_lbl = format!("{} CCTV", egui_phosphor::regular::EYE);
                    let cctv_r = pill_button(ui, &cctv_lbl, cctv_on, p);
                    track_tooltip(&cctv_r, "TOGGLE SURVEILLANCE CCTV CAMERA MODE");
                    if cctv_r.clicked() {
                        player.crt.mode = if cctv_on { CrtMode::Off } else { CrtMode::Cctv };
                    }

                    // Themed Alien CRT Terminal Filter toggle pill!
                    let crt_is_on = matches!(player.crt.mode, CrtMode::ThemedCrt | CrtMode::PhosphorColor);
                    let crt_lbl = format!(
                        "{} CRT: {}",
                        egui_phosphor::regular::TELEVISION_SIMPLE,
                        if crt_is_on { player.crt.mode.label() } else { "OFF" }
                    );
                    let crt_r = pill_button(ui, &crt_lbl, crt_is_on, p);
                    track_tooltip(
                        &crt_r,
                        "CYCLE THEMED CRT TERMINAL FILTER (OFF / ALIEN CRT / COLOR CRT)",
                    );
                    if crt_r.clicked() {
                        player.crt.mode = player.crt.mode.next();
                    }

                    // Subtitles CC toggle
                    if !player.subtitle_cues.is_empty() {
                        let cc_r = pill_button(ui, "CC", player.subtitles_enabled, p);
                        track_tooltip(&cc_r, "TOGGLE SUBTITLES (C)");
                        if cc_r.clicked() {
                            player.subtitles_enabled = !player.subtitles_enabled;
                        }
                    }

                    let fill_r = pill_button(ui, "FILL", player.scale_mode == VideoScaleMode::Fill, p);
                    track_tooltip(&fill_r, "FILL VIEWPORT");
                    if fill_r.clicked() {
                        player.scale_mode = VideoScaleMode::Fill;
                    }
                    let fit_r = pill_button(ui, "FIT", player.scale_mode == VideoScaleMode::Fit, p);
                    track_tooltip(&fit_r, "FIT TO VIEWPORT");
                    if fit_r.clicked() {
                        player.scale_mode = VideoScaleMode::Fit;
                    }

                    let loop_r = pill_button(
                        ui,
                        player.loop_mode.label(),
                        player.loop_mode != crate::viewers::audio_viewer::LoopMode::Off,
                        p,
                    );
                    track_tooltip(&loop_r, "CYCLE VIDEO LOOP MODE (OFF / ALL / ONE)");
                    if loop_r.clicked() {
                        player.loop_mode = player.loop_mode.next();
                        player.loop_mode.save();
                    }

                    let spd_lbl = format!("{:.2}x", player.speed);
                    let spd_r = pill_button(ui, &spd_lbl, (player.speed - 1.0).abs() > 0.01, p);
                    track_tooltip(&spd_r, "CYCLE PLAYBACK SPEED");
                    if spd_r.clicked() {
                        player.speed = match (player.speed * 100.0).round() as i32 {
                            50 => 0.75,
                            75 => 1.0,
                            100 => 1.25,
                            125 => 1.5,
                            150 => 2.0,
                            _ => 0.5,
                        };
                        player.apply_speed();
                    }

                    if render_capsule_volume_slider(ui, &mut player.volume, p) {
                        player.muted = false;
                        player.apply_volume();
                    }
                    let mute_icon = if player.muted || player.volume < 0.01 {
                        egui_phosphor::regular::SPEAKER_SLASH
                    } else {
                        egui_phosphor::regular::SPEAKER_HIGH
                    };
                    let mute_r = pill_button(ui, mute_icon, player.muted, p);
                    track_tooltip(&mute_r, "MUTE / UNMUTE (M)");
                    if mute_r.clicked() {
                        player.muted = !player.muted;
                        player.apply_volume();
                    }
                });
            });
        });
}


fn clock_calendar_pill(ui: &mut Ui, active: bool, p: &Palette) -> Response {
    use chrono::Local;
    let now = Local::now();
    let time_str = now.format("%H:%M").to_string();
    let label = format!("{} {}", egui_phosphor::regular::CALENDAR_BLANK, time_str);
    pill_button(ui, &label, active, p)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn month_name_upper(month: u32) -> &'static str {
    match month {
        1 => "JANUARY",
        2 => "FEBRUARY",
        3 => "MARCH",
        4 => "APRIL",
        5 => "MAY",
        6 => "JUNE",
        7 => "JULY",
        8 => "AUGUST",
        9 => "SEPTEMBER",
        10 => "OCTOBER",
        11 => "NOVEMBER",
        12 => "DECEMBER",
        _ => "MONTH",
    }
}

/// Draw a rotated rounded-capsule clock hand (filled or outlined) anchored at `center`.
#[allow(clippy::too_many_arguments)]
fn paint_capsule_hand(
    painter: &egui::Painter,
    center: Pos2,
    angle_rad: f32,
    start_r: f32,
    end_r: f32,
    half_w: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let dir = Vec2::new(angle_rad.cos(), angle_rad.sin());
    let perp = Vec2::new(-dir.y, dir.x);
    let p_start = center + dir * start_r;
    let p_end = center + dir * end_r;

    let arc_steps = 8usize;
    let mut pts = Vec::with_capacity((arc_steps + 1) * 2);
    // Semicircle around tip (p_end)
    for i in 0..=arc_steps {
        let t = i as f32 / arc_steps as f32;
        let a = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::PI;
        let v = dir * (a.cos() * half_w) + perp * (a.sin() * half_w);
        pts.push(p_end + v);
    }
    // Semicircle around base (p_start)
    for i in 0..=arc_steps {
        let t = i as f32 / arc_steps as f32;
        let a = std::f32::consts::FRAC_PI_2 + t * std::f32::consts::PI;
        let v = dir * (a.cos() * half_w) + perp * (a.sin() * half_w);
        pts.push(p_start + v);
    }
    painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
}

/// Movable floating Calendar & Clock dialog matching UFO-Neo's Themes & Fonts window design.
pub fn render_clock_calendar_window(
    ctx: &egui::Context,
    open: &mut bool,
    cal_year: &mut i32,
    cal_month: &mut u32,
    clock_24h: &mut bool,
    p: &Palette,
) {
    use chrono::{Datelike, Local, NaiveDate, Timelike};
    if !*open {
        return;
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(250));

    let now = Local::now();
    let today_y = now.year();
    let today_m = now.month();
    let today_d = now.day();

    let mut close_clicked = false;
    let win_frame = egui::Frame::NONE
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.2_f32, p.border_strong))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(0));

    let default_x = (ctx.screen_rect().right() - 880.0).max(20.0);
    egui::Window::new("ufo_clock_calendar_window")
        .title_bar(false)
        .order(egui::Order::Foreground)
        .frame(win_frame)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(Pos2::new(default_x, 56.0))
        .show(ctx, |ui| {
            let total_win_w = 556.0;
            ui.set_min_width(total_win_w);
            ui.set_max_width(total_win_w);
            ui.spacing_mut().item_spacing.y = 0.0;

            // Custom full-bleed draggable header bar
            let (hdr_rect, hdr_resp) =
                ui.allocate_exact_size(Vec2::new(total_win_w, 36.0), Sense::hover());
            if hdr_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            ui.painter().rect_filled(
                hdr_rect,
                CornerRadius {
                    nw: 13,
                    ne: 13,
                    sw: 0,
                    se: 0,
                },
                p.bg_surface_alt,
            );
            ui.painter().line_segment(
                [
                    Pos2::new(hdr_rect.left(), hdr_rect.bottom()),
                    Pos2::new(hdr_rect.right(), hdr_rect.bottom()),
                ],
                Stroke::new(1.0_f32, p.border_subtle),
            );
            ui.painter().text(
                Pos2::new(hdr_rect.left() + 14.0, hdr_rect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{}  CALENDAR & CLOCK", egui_phosphor::regular::CLOCK),
                FontId::proportional(12.0),
                p.accent_text,
            );

            // 12H / 24H toggle chip in header
            let fmt_rect = Rect::from_center_size(
                Pos2::new(hdr_rect.right() - 60.0, hdr_rect.center().y),
                Vec2::new(42.0, 20.0),
            );
            let fmt_r = ui
                .interact(fmt_rect, ui.id().with("ufo_clock_fmt_btn"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            ui.painter().rect(
                fmt_rect,
                CornerRadius::same(10),
                if fmt_r.hovered() { p.bg_surface } else { Color32::TRANSPARENT },
                Stroke::new(1.0_f32, p.border_strong),
                StrokeKind::Inside,
            );
            ui.painter().text(
                fmt_rect.center(),
                egui::Align2::CENTER_CENTER,
                if *clock_24h { "24H" } else { "12H" },
                FontId::monospace(10.0),
                p.text_primary,
            );
            if fmt_r.clicked() {
                *clock_24h = !*clock_24h;
            }

            // Close button
            let close_rect = Rect::from_center_size(
                Pos2::new(hdr_rect.right() - 18.0, hdr_rect.center().y),
                Vec2::splat(24.0),
            );
            let close_r = ui
                .interact(close_rect, ui.id().with("ufo_clock_close"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if close_r.hovered() {
                ui.painter().circle_filled(close_rect.center(), 10.0, p.bg_surface);
            }
            ui.painter().text(
                close_rect.center(),
                egui::Align2::CENTER_CENTER,
                egui_phosphor::regular::X,
                FontId::proportional(13.0),
                p.text_primary,
            );
            if close_r.clicked() {
                close_clicked = true;
            }

            ui.spacing_mut().item_spacing.y = 4.0;
            egui::Frame::NONE
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        // Persistent interactive Calendar state (0=Days, 1=Months, 2=Years)
                        let cal_mode_id = egui::Id::new("ufo_cal_picker_mode");
                        let cal_sel_id = egui::Id::new("ufo_cal_selected_ymd");
                        let cal_yr_page_id = egui::Id::new("ufo_cal_year_page");
                        let mut cal_mode: u8 = ui.ctx().data(|d| d.get_temp(cal_mode_id)).unwrap_or(0);
                        let mut sel_ymd: (i32, u32, u32) = ui
                            .ctx()
                            .data(|d| d.get_temp(cal_sel_id))
                            .unwrap_or((today_y, today_m, today_d));
                        let mut year_page_start: i32 = ui
                            .ctx()
                            .data(|d| d.get_temp(cal_yr_page_id))
                            .unwrap_or((*cal_year / 12) * 12);

                        // =========================================================
                        // LEFT COLUMN: CLEAN MINIMALIST NEO-SWISS WATCH FACE
                        // =========================================================
                        ui.vertical(|ui| {
                            ui.set_width(216.0);
                            let dial_box = 186.0;
                            let (dial_rect, _) = ui.allocate_exact_size(
                                Vec2::new(216.0, dial_box),
                                Sense::hover(),
                            );
                            let painter = ui.painter();
                            let c = dial_rect.center();
                            let r = 86.0f32;

                            // Clean recessed circular dial with subtle outer ring
                            painter.circle_filled(c, r, p.bg_canvas);
                            painter.circle_stroke(c, r, Stroke::new(1.4_f32, p.border_strong));

                            // Minimal 12 hour markers (accented cardinals at 12/3/6/9, crisp dots elsewhere)
                            for i in 0..12 {
                                let ang = (i as f32 / 12.0) * std::f32::consts::TAU
                                    - std::f32::consts::FRAC_PI_2;
                                let is_cardinal = i % 3 == 0;
                                if is_cardinal {
                                    let outer = r - 7.0;
                                    let inner = r - 17.0;
                                    let p1 = Pos2::new(c.x + ang.cos() * inner, c.y + ang.sin() * inner);
                                    let p2 = Pos2::new(c.x + ang.cos() * outer, c.y + ang.sin() * outer);
                                    painter.line_segment([p1, p2], Stroke::new(2.4_f32, p.text_primary));
                                } else {
                                    let dot_r = r - 11.0;
                                    let pt = Pos2::new(c.x + ang.cos() * dot_r, c.y + ang.sin() * dot_r);
                                    painter.circle_filled(pt, 1.6, p.text_muted);
                                }
                            }

                            // Smooth continuous hand angles (no cluttered text inside the dial!)
                            let secs_f = now.second() as f32
                                + (now.nanosecond() as f32 / 1_000_000_000.0);
                            let mins_f = now.minute() as f32 + secs_f / 60.0;
                            let hrs_f = (now.hour() % 12) as f32 + mins_f / 60.0;

                            let hr_ang = (hrs_f / 12.0) * std::f32::consts::TAU
                                - std::f32::consts::FRAC_PI_2;
                            let min_ang = (mins_f / 60.0) * std::f32::consts::TAU
                                - std::f32::consts::FRAC_PI_2;
                            let sec_ang = (secs_f / 60.0) * std::f32::consts::TAU
                                - std::f32::consts::FRAC_PI_2;

                            // Hour hand: refined solid pill
                            paint_capsule_hand(
                                painter,
                                c,
                                hr_ang,
                                -8.0,
                                r * 0.48,
                                4.4,
                                p.text_primary,
                                Stroke::NONE,
                            );

                            // Minute hand: slender precision capsule
                            paint_capsule_hand(
                                painter,
                                c,
                                min_ang,
                                -10.0,
                                r * 0.72,
                                2.8,
                                p.text_secondary,
                                Stroke::NONE,
                            );

                            // Second hand: crisp accent sweeping needle with counterweight tail
                            let sec_tail = Pos2::new(
                                c.x - sec_ang.cos() * 14.0,
                                c.y - sec_ang.sin() * 14.0,
                            );
                            let sec_tip = Pos2::new(
                                c.x + sec_ang.cos() * (r * 0.78),
                                c.y + sec_ang.sin() * (r * 0.78),
                            );
                            painter.line_segment(
                                [sec_tail, sec_tip],
                                Stroke::new(1.3_f32, p.accent_text),
                            );

                            // Center pivot jewel
                            painter.circle_filled(c, 4.4, p.accent_text);
                            painter.circle_filled(c, 1.9, p.bg_canvas);

                            ui.add_space(6.0);
                            // Crisp digital time pill cleanly placed BELOW the dial (zero hand overlap!)
                            let digital_full = if *clock_24h {
                                now.format("%H:%M:%S").to_string()
                            } else {
                                now.format("%-I:%M:%S %p").to_string()
                            };
                            ui.vertical_centered(|ui| {
                                egui::Frame::NONE
                                    .fill(p.bg_canvas)
                                    .stroke(Stroke::new(1.0_f32, p.border_subtle))
                                    .corner_radius(CornerRadius::same(11))
                                    .inner_margin(Margin::symmetric(12, 4))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(digital_full)
                                                .monospace()
                                                .size(13.5)
                                                .strong()
                                                .color(p.text_primary),
                                        );
                                    });
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(
                                        now.format("%A").to_string().to_uppercase(),
                                    )
                                    .font(display_font(11.0))
                                    .color(p.accent_text),
                                );
                                ui.label(
                                    egui::RichText::new(
                                        now.format("%d %B %Y").to_string().to_uppercase(),
                                    )
                                    .monospace()
                                    .size(10.0)
                                    .color(p.text_secondary),
                                );
                            });
                        });

                        // Crisp vertical divider
                        let (div_r, _) =
                            ui.allocate_exact_size(Vec2::new(1.0, 266.0), Sense::hover());
                        ui.painter()
                            .rect_filled(div_r, CornerRadius::ZERO, p.border_subtle);
                        ui.add_space(10.0);

                        // =========================================================
                        // RIGHT COLUMN: INTERACTIVE YEAR / MONTH / DATE CALENDAR
                        // =========================================================
                        ui.vertical(|ui| {
                            ui.set_width(284.0);

                            // Interactive Month & Year selector pills + prev/today/next controls
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let m_lbl = format!(
                                    "{} {}",
                                    &month_name_upper(*cal_month)[..3],
                                    if cal_mode == 1 { "▴" } else { "▾" }
                                );
                                let m_r = pill_button(ui, &m_lbl, cal_mode == 1, p);
                                track_tooltip(&m_r, "PICK MONTH");
                                if m_r.clicked() {
                                    cal_mode = if cal_mode == 1 { 0 } else { 1 };
                                }

                                let y_lbl = format!(
                                    "{} {}",
                                    *cal_year,
                                    if cal_mode == 2 { "▴" } else { "▾" }
                                );
                                let y_r = pill_button(ui, &y_lbl, cal_mode == 2, p);
                                track_tooltip(&y_r, "PICK YEAR");
                                if y_r.clicked() {
                                    if cal_mode == 2 {
                                        cal_mode = 0;
                                    } else {
                                        year_page_start = (*cal_year / 12) * 12;
                                        cal_mode = 2;
                                    }
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if pill_button(
                                            ui,
                                            egui_phosphor::regular::CARET_RIGHT,
                                            false,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            match cal_mode {
                                                2 => year_page_start += 12,
                                                1 => *cal_year += 1,
                                                _ => {
                                                    if *cal_month >= 12 {
                                                        *cal_month = 1;
                                                        *cal_year += 1;
                                                    } else {
                                                        *cal_month += 1;
                                                    }
                                                }
                                            }
                                        }
                                        let is_today_view = *cal_year == today_y
                                            && *cal_month == today_m
                                            && cal_mode == 0
                                            && sel_ymd == (today_y, today_m, today_d);
                                        if pill_button(ui, "TODAY", is_today_view, p).clicked() {
                                            *cal_year = today_y;
                                            *cal_month = today_m;
                                            sel_ymd = (today_y, today_m, today_d);
                                            cal_mode = 0;
                                        }
                                        if pill_button(
                                            ui,
                                            egui_phosphor::regular::CARET_LEFT,
                                            false,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            match cal_mode {
                                                2 => year_page_start -= 12,
                                                1 => *cal_year -= 1,
                                                _ => {
                                                    if *cal_month <= 1 {
                                                        *cal_month = 12;
                                                        *cal_year -= 1;
                                                    } else {
                                                        *cal_month -= 1;
                                                    }
                                                }
                                            }
                                        }
                                    },
                                );
                            });

                            ui.add_space(10.0);

                            if cal_mode == 1 {
                                // 3x4 Quick Month Grid
                                let months = [
                                    "JAN", "FEB", "MAR", "APR", "MAY", "JUN",
                                    "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
                                ];
                                let mw = 88.0;
                                let mh = 42.0;
                                for row in 0..4 {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        for col in 0..3 {
                                            let m_idx = (row * 3 + col + 1) as u32;
                                            let is_cur = m_idx == *cal_month;
                                            let (rect, resp) = ui.allocate_exact_size(
                                                Vec2::new(mw, mh),
                                                Sense::click(),
                                            );
                                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                            let bg = if is_cur {
                                                p.accent
                                            } else if resp.hovered() {
                                                p.bg_surface_alt
                                            } else {
                                                p.bg_canvas
                                            };
                                            ui.painter().rect(
                                                rect,
                                                CornerRadius::same(10),
                                                bg,
                                                Stroke::new(
                                                    1.0_f32,
                                                    if is_cur { p.border_strong } else { p.border_subtle },
                                                ),
                                                StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                months[(m_idx - 1) as usize],
                                                FontId::monospace(11.5),
                                                if is_cur { p.on_accent } else { p.text_primary },
                                            );
                                            if resp.clicked() {
                                                *cal_month = m_idx;
                                                cal_mode = 0;
                                            }
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                            } else if cal_mode == 2 {
                                // 3x4 Quick Year Grid (12-year pages with < / >)
                                let yw = 88.0;
                                let yh = 42.0;
                                for row in 0..4 {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        for col in 0..3 {
                                            let yr = year_page_start + (row * 3 + col) as i32;
                                            let is_cur = yr == *cal_year;
                                            let is_now = yr == today_y;
                                            let (rect, resp) = ui.allocate_exact_size(
                                                Vec2::new(yw, yh),
                                                Sense::click(),
                                            );
                                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                            let bg = if is_cur {
                                                p.accent
                                            } else if resp.hovered() {
                                                p.bg_surface_alt
                                            } else {
                                                p.bg_canvas
                                            };
                                            let stroke_col = if is_now && !is_cur {
                                                p.accent_text
                                            } else if is_cur {
                                                p.border_strong
                                            } else {
                                                p.border_subtle
                                            };
                                            ui.painter().rect(
                                                rect,
                                                CornerRadius::same(10),
                                                bg,
                                                Stroke::new(1.0_f32, stroke_col),
                                                StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                format!("{}", yr),
                                                FontId::monospace(11.5),
                                                if is_cur { p.on_accent } else { p.text_primary },
                                            );
                                            if resp.clicked() {
                                                *cal_year = yr;
                                                cal_mode = 0;
                                            }
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                            } else {
                                // Weekday headers (Monday - Sunday)
                                let cell_w = 38.0;
                                let cell_h = 28.0;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.5;
                                    for (di, wd) in ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
                                        .iter()
                                        .enumerate()
                                    {
                                        let (r_wd, _) = ui.allocate_exact_size(
                                            Vec2::new(cell_w, 18.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().text(
                                            r_wd.center(),
                                            egui::Align2::CENTER_CENTER,
                                            *wd,
                                            FontId::monospace(10.0),
                                            if di >= 5 { p.accent_text } else { p.text_muted },
                                        );
                                    }
                                });

                                ui.add_space(4.0);

                                // Clickable Calendar day grid (6 rows max)
                                let first_offset = NaiveDate::from_ymd_opt(*cal_year, *cal_month, 1)
                                    .map(|d| d.weekday().num_days_from_monday() as usize)
                                    .unwrap_or(0);
                                let total_days = days_in_month(*cal_year, *cal_month) as usize;
                                let total_cells = first_offset + total_days;
                                let rows = (total_cells + 6) / 7;

                                for row in 0..rows {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.5;
                                        for col in 0..7 {
                                            let slot = row * 7 + col;
                                            let has_day = slot >= first_offset
                                                && slot < first_offset + total_days;
                                            let (rect, resp) = ui.allocate_exact_size(
                                                Vec2::new(cell_w, cell_h),
                                                if has_day { Sense::click() } else { Sense::hover() },
                                            );
                                            if has_day {
                                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                                let day_num = (slot - first_offset + 1) as u32;
                                                let is_today = *cal_year == today_y
                                                    && *cal_month == today_m
                                                    && day_num == today_d;
                                                let is_selected = sel_ymd == (*cal_year, *cal_month, day_num);
                                                let is_weekend = col >= 5;
                                                if resp.clicked() {
                                                    sel_ymd = (*cal_year, *cal_month, day_num);
                                                }
                                                if is_today {
                                                    let stroke_col = if crate::theme::contrast_ratio(
                                                        p.accent,
                                                        p.bg_surface,
                                                    ) < 1.8
                                                    {
                                                        p.border_strong
                                                    } else {
                                                        p.accent
                                                    };
                                                    ui.painter().rect(
                                                        rect.shrink(1.5),
                                                        CornerRadius::same(10),
                                                        p.accent,
                                                        Stroke::new(1.2_f32, stroke_col),
                                                        StrokeKind::Inside,
                                                    );
                                                    ui.painter().text(
                                                        rect.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        format!("{}", day_num),
                                                        FontId::monospace(11.5),
                                                        p.on_accent,
                                                    );
                                                } else if is_selected {
                                                    ui.painter().rect(
                                                        rect.shrink(1.5),
                                                        CornerRadius::same(10),
                                                        p.bg_surface_alt,
                                                        Stroke::new(1.3_f32, p.accent_text),
                                                        StrokeKind::Inside,
                                                    );
                                                    ui.painter().text(
                                                        rect.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        format!("{}", day_num),
                                                        FontId::monospace(11.5),
                                                        p.accent_text,
                                                    );
                                                } else {
                                                    if resp.hovered() {
                                                        ui.painter().rect_filled(
                                                            rect.shrink(1.5),
                                                            CornerRadius::same(10),
                                                            p.bg_surface_alt,
                                                        );
                                                    }
                                                    ui.painter().text(
                                                        rect.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        format!("{}", day_num),
                                                        FontId::monospace(11.0),
                                                        if is_weekend {
                                                            p.text_secondary
                                                        } else {
                                                            p.text_primary
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    });
                                }
                            }

                            ui.add_space(6.0);
                            // Selected date summary + day delta vs today
                            let footer_txt = if let (Some(sel_d), Some(tod_d)) = (
                                NaiveDate::from_ymd_opt(sel_ymd.0, sel_ymd.1, sel_ymd.2),
                                NaiveDate::from_ymd_opt(today_y, today_m, today_d),
                            ) {
                                let delta = (sel_d - tod_d).num_days();
                                let delta_lbl = if delta == 0 {
                                    "TODAY".to_string()
                                } else if delta > 0 {
                                    format!("+{}D", delta)
                                } else {
                                    format!("{}D", delta)
                                };
                                format!(
                                    "{} · {} · WK {:02}",
                                    sel_d.format("%a %d %b %Y").to_string().to_uppercase(),
                                    delta_lbl,
                                    sel_d.iso_week().week()
                                )
                            } else {
                                format!("WEEK {:02} · DAY {}", now.iso_week().week(), now.ordinal())
                            };
                            ui.label(
                                egui::RichText::new(footer_txt)
                                    .monospace()
                                    .size(9.5)
                                    .color(p.text_muted),
                            );
                        });

                        ui.ctx().data_mut(|d| {
                            d.insert_temp(cal_mode_id, cal_mode);
                            d.insert_temp(cal_sel_id, sel_ymd);
                            d.insert_temp(cal_yr_page_id, year_page_start);
                        });
                    });
                });
        });

    if close_clicked {
        *open = false;
    }
}

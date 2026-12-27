use crate::detector::detect_audio_extension;
use crate::spring::track_tooltip;
use crate::theme::{display_font, paint_chamfered_frame, Palette};
use crate::viewers::media_probe::{
    discover_sibling_playlist, extract_embedded_cover_art, find_tool, format_timecode, probe_media,
    AudioVizTap, FfmpegPcmSource, MediaProbeInfo, TapSource,
};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2,
};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

/// Panic-safe wrapper around any `rodio::Source` so malformed `.m4a`/AAC frames or EOF
/// inside native Symphonia decoders can NEVER crash-close the desktop app.
struct CatchUnwindSource<S> {
    inner: S,
    panicked: bool,
}

impl<S: Source<Item = f32>> CatchUnwindSource<S> {
    fn new(inner: S) -> Self {
        Self {
            inner,
            panicked: false,
        }
    }
}

impl<S: Source<Item = f32>> Iterator for CatchUnwindSource<S> {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.panicked {
            return None;
        }
        match catch_unwind(AssertUnwindSafe(|| self.inner.next())) {
            Ok(sample) => sample,
            Err(_) => {
                self.panicked = true;
                None
            }
        }
    }
}

impl<S: Source<Item = f32>> Source for CatchUnwindSource<S> {
    fn current_frame_len(&self) -> Option<usize> {
        if self.panicked { None } else { self.inner.current_frame_len() }
    }
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMode {
    Off,
    One,
    All,
}

impl LoopMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "LOOP OFF",
            Self::All => "LOOP ALL",
            Self::One => "LOOP ONE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VizStyle {
    Bars,
    Wave,
    Dual,
}

impl VizStyle {
    pub fn next(self) -> Self {
        match self {
            Self::Bars => Self::Wave,
            Self::Wave => Self::Dual,
            Self::Dual => Self::Bars,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bars => "SPECTRUM",
            Self::Wave => "WAVEFORM",
            Self::Dual => "DUAL VIZ",
        }
    }
}

pub struct AudioPlayer {
    pub path: PathBuf,
    pub info: MediaProbeInfo,
    pub playlist: Vec<PathBuf>,
    pub playlist_idx: usize,
    pub folder_search_open: bool,
    pub folder_search_query: String,
    pub playing: bool,
    pub position_secs: f64,
    pub scrub_preview_secs: Option<f64>,
    pub volume: f32,
    pub muted: bool,
    pub speed: f32,
    pub loop_mode: LoopMode,
    pub shuffle: bool,
    pub viz_style: VizStyle,
    pub backend_label: String,
    pub error_msg: Option<String>,
    pub cover_rgba: Option<(u32, u32, Vec<u8>)>,
    pub cover_tex: Option<TextureHandle>,
    pub viz_bars: Vec<f32>,
    pub viz_peaks: Vec<f32>,
    pub viz_wave: Vec<f32>,
    pub disc_angle: f32,
    disc_drag_angle: Option<f32>,

    // Audio playback internals
    _stream: Option<OutputStream>,
    stream_handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
    tap: AudioVizTap,
    last_tick: Instant,
    raw_samples: Vec<f32>,
    seek_base_secs: f64,
    audio_samples_played: Option<Arc<AtomicU64>>,
}

impl AudioPlayer {
    pub fn open(path: &Path) -> Self {
        Self::open_at(path, None, false)
    }

    pub fn open_at(path: &Path, seek_secs: Option<f64>, start_paused: bool) -> Self {
        let info = probe_media(path).unwrap_or_default();
        let cover_rgba = extract_embedded_cover_art(path);
        let playlist = discover_sibling_playlist(path, crate::detector::is_media_extension);
        let playlist_idx = playlist.iter().position(|p| p == path).unwrap_or(0);

        let (_stream, stream_handle, init_err) = match OutputStream::try_default() {
            Ok((st, h)) => (Some(st), Some(h), None),
            Err(e) => (None, None, Some(format!("AUDIO DEVICE ERROR: {}", e))),
        };

        let mut player = Self {
            path: path.to_path_buf(),
            info,
            playlist,
            playlist_idx,
            folder_search_open: false,
            folder_search_query: String::new(),
            playing: false,
            position_secs: 0.0,
            scrub_preview_secs: None,
            volume: 0.85,
            muted: false,
            speed: 1.0,
            loop_mode: LoopMode::Off,
            shuffle: false,
            viz_style: VizStyle::Dual,
            backend_label: "READY".to_string(),
            error_msg: init_err,
            cover_rgba,
            cover_tex: None,
            viz_bars: vec![0.0; 48],
            viz_peaks: vec![0.0; 48],
            viz_wave: vec![0.0; 128],
            disc_angle: 0.0,
            disc_drag_angle: None,
            _stream,
            stream_handle,
            sink: None,
            tap: AudioVizTap::new(1024),
            last_tick: Instant::now(),
            raw_samples: Vec::with_capacity(1024),
            seek_base_secs: 0.0,
            audio_samples_played: None,
        };

        if player.error_msg.is_none() {
            player.start_from(seek_secs.unwrap_or(0.0).max(0.0), !start_paused);
        }
        player
    }

    pub fn load_track(&mut self, new_path: &Path) {
        self.stop_sink();
        self.path = new_path.to_path_buf();
        self.info = probe_media(new_path).unwrap_or_default();
        self.cover_rgba = extract_embedded_cover_art(new_path);
        self.cover_tex = None;
        self.playlist = discover_sibling_playlist(new_path, crate::detector::is_media_extension);
        self.playlist_idx = self
            .playlist
            .iter()
            .position(|p| p == new_path)
            .unwrap_or(0);
        self.position_secs = 0.0;
        self.error_msg = None;
        self.start_from(0.0, true);
    }

    pub fn stop_sink(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.tap.clear();
        self.audio_samples_played = None;
        self.playing = false;
    }

    pub fn start_from(&mut self, seek_secs: f64, autoplay: bool) {
        self.stop_sink();
        let Some(ref handle) = self.stream_handle else {
            self.error_msg = Some("NO AUDIO OUTPUT DEVICE AVAILABLE".to_string());
            return;
        };
        let Ok(sink) = Sink::try_new(handle) else {
            self.error_msg = Some("FAILED TO INITIALIZE AUDIO SINK".to_string());
            return;
        };

        let clamped_seek = if self.info.duration_secs > 0.0 {
            seek_secs.clamp(0.0, (self.info.duration_secs - 0.1).max(0.0))
        } else {
            seek_secs.max(0.0)
        };

        let mut loaded = false;
        let mut played_counter: Option<Arc<AtomicU64>> = None;

        // 1. Prefer FFmpeg streaming PCM first when available: 100% crash-free on .m4a/AAC/Opus/WMA/ALAC & EOF!
        if find_tool("ffmpeg").is_some() {
            if let Ok(src) = FfmpegPcmSource::spawn(&self.path, clamped_seek, None, 48_000) {
                played_counter = Some(src.played_samples_handle());
                let tapped = TapSource::new(src, self.tap.clone());
                sink.append(tapped);
                self.backend_label = "FFMPEG STREAM".to_string();
                loaded = true;
            }
        }

        // 2. Panic-safe native Symphonia/Rodio fallback when FFmpeg is absent
        if !loaded {
            if let Ok(file) = File::open(&self.path) {
                let dec_res = catch_unwind(AssertUnwindSafe(|| Decoder::new(BufReader::new(file))));
                if let Ok(Ok(mut dec)) = dec_res {
                    if self.info.duration_secs <= 0.0 {
                        if let Some(d) = dec.total_duration() {
                            self.info.duration_secs = d.as_secs_f64();
                        }
                    }
                    if self.info.sample_rate == 0 {
                        self.info.sample_rate = dec.sample_rate();
                    }
                    if self.info.channels == 0 {
                        self.info.channels = dec.channels() as u32;
                    }
                    if clamped_seek > 0.05 {
                        let _ = catch_unwind(AssertUnwindSafe(|| {
                            let _ = dec.try_seek(Duration::from_secs_f64(clamped_seek));
                        }));
                    }
                    let safe_src = CatchUnwindSource::new(dec.convert_samples::<f32>());
                    let tapped = TapSource::new(safe_src, self.tap.clone());
                    sink.append(tapped);
                    self.backend_label = "NATIVE SYMPHONIA".to_string();
                    loaded = true;
                }
            }
        }

        if !loaded {
            self.error_msg = Some("UNABLE TO DECODE AUDIO FORMAT (INSTALL FFMPEG FOR 100% CODEC SUPPORT)".to_string());
            return;
        }

        sink.set_volume(if self.muted { 0.0 } else { self.volume });
        sink.set_speed(self.speed);
        if !autoplay {
            sink.pause();
        }
        self.sink = Some(sink);
        self.audio_samples_played = played_counter;
        self.seek_base_secs = clamped_seek;
        self.playing = autoplay;
        self.position_secs = clamped_seek;
        self.scrub_preview_secs = None;
        self.last_tick = Instant::now();
        self.error_msg = None;
    }

    pub fn toggle_play(&mut self) {
        if self.sink.is_none() {
            self.start_from(self.position_secs, true);
            return;
        }
        if let Some(ref sink) = self.sink {
            if self.playing {
                sink.pause();
                self.playing = false;
            } else {
                if sink.empty() {
                    self.start_from(0.0, true);
                    return;
                }
                sink.play();
                self.playing = true;
                self.last_tick = Instant::now();
            }
        }
    }

    pub fn seek_to(&mut self, secs: f64) {
        let was_playing = self.playing;
        self.start_from(secs, was_playing);
    }

    pub fn seek_relative(&mut self, delta: f64) {
        self.seek_to(self.position_secs + delta);
    }

    pub fn apply_volume(&mut self) {
        if let Some(ref sink) = self.sink {
            sink.set_volume(if self.muted { 0.0 } else { self.volume });
        }
    }

    pub fn apply_speed(&mut self) {
        if let Some(ref sink) = self.sink {
            sink.set_speed(self.speed);
        }
    }

    pub fn next_track(&mut self) -> Option<PathBuf> {
        if self.playlist.len() <= 1 {
            if self.loop_mode != LoopMode::Off {
                self.start_from(0.0, true);
            }
            return None;
        }
        let next_idx = if self.shuffle {
            let t = self.last_tick.elapsed().subsec_nanos() as usize;
            (self.playlist_idx + 1 + (t % (self.playlist.len() - 1))) % self.playlist.len()
        } else {
            (self.playlist_idx + 1) % self.playlist.len()
        };
        let p = self.playlist[next_idx].clone();
        self.load_track(&p);
        Some(p)
    }

    pub fn prev_track(&mut self) -> Option<PathBuf> {
        if self.position_secs > 3.0 || self.playlist.len() <= 1 {
            self.start_from(0.0, true);
            return None;
        }
        let prev_idx = if self.playlist_idx == 0 {
            self.playlist.len() - 1
        } else {
            self.playlist_idx - 1
        };
        let p = self.playlist[prev_idx].clone();
        self.load_track(&p);
        Some(p)
    }

    /// Step playback clock, handle auto-advance/loop, and update live spectrum bars.
    pub fn tick(&mut self, dt: f32) -> Option<PathBuf> {
        let mut switched_track = None;
        if self.playing {
            let elapsed = self.last_tick.elapsed().as_secs_f64();
            self.last_tick = Instant::now();
            if let Some(ref counter) = self.audio_samples_played {
                let played = counter.load(Ordering::Relaxed);
                if played > 0 {
                    // Exact hardware-paced PCM clock (stereo 48kHz)
                    self.position_secs = self.seek_base_secs + (played / 2) as f64 / 48_000.0;
                } else {
                    self.position_secs += elapsed * self.speed as f64;
                }
            } else {
                self.position_secs += elapsed * self.speed as f64;
            }
            if self.info.duration_secs > 0.0 {
                self.position_secs = self.position_secs.min(self.info.duration_secs);
            }
            self.disc_angle = (self.disc_angle + dt * 1.15 * self.speed) % std::f32::consts::TAU;

            let finished = self
                .sink
                .as_ref()
                .map_or(false, |s| s.empty() && self.position_secs > 0.35);
            if finished {
                match self.loop_mode {
                    LoopMode::One => {
                        self.start_from(0.0, true);
                    }
                    LoopMode::All => {
                        if self.playlist.len() > 1 {
                            switched_track = self.next_track();
                        } else {
                            self.start_from(0.0, true);
                        }
                    }
                    LoopMode::Off => {
                        self.playing = false;
                        self.position_secs = self.info.duration_secs.max(self.position_secs);
                    }
                }
            }
        } else {
            self.last_tick = Instant::now();
        }

        // Update live visualizer bars & waveform from AudioVizTap
        self.tap.snapshot(&mut self.raw_samples);
        let n_bars = self.viz_bars.len();
        if self.playing && self.raw_samples.len() >= n_bars {
            let chunk_sz = (self.raw_samples.len() / n_bars).max(1);
            for i in 0..n_bars {
                let slice = &self.raw_samples[i * chunk_sz..((i + 1) * chunk_sz).min(self.raw_samples.len())];
                let mut energy = 0.0f32;
                let mut diff_energy = 0.0f32;
                let mut prev = 0.0f32;
                for &s in slice {
                    energy += s * s;
                    diff_energy += (s - prev).abs();
                    prev = s;
                }
                let rms = (energy / slice.len().max(1) as f32).sqrt();
                let hi = diff_energy / slice.len().max(1) as f32;
                // Shape frequency distribution across bars for musical response
                let freq_t = i as f32 / (n_bars - 1) as f32;
                let raw_h = ((rms * (1.0 - freq_t * 0.45) + hi * (0.25 + freq_t * 1.4)) * 2.4)
                    .clamp(0.03, 1.0);
                self.viz_bars[i] = self.viz_bars[i] * 0.68 + raw_h * 0.32;
                if self.viz_bars[i] > self.viz_peaks[i] {
                    self.viz_peaks[i] = self.viz_bars[i];
                } else {
                    self.viz_peaks[i] = (self.viz_peaks[i] - dt * 0.65).max(self.viz_bars[i]);
                }
            }
            let wave_len = self.viz_wave.len();
            let step = (self.raw_samples.len() / wave_len).max(1);
            for i in 0..wave_len {
                let s = self.raw_samples.get(i * step).copied().unwrap_or(0.0);
                self.viz_wave[i] = self.viz_wave[i] * 0.45 + s * 0.55;
            }
        } else {
            for i in 0..n_bars {
                self.viz_bars[i] *= (1.0 - dt * 6.0).max(0.0);
                self.viz_peaks[i] *= (1.0 - dt * 2.5).max(0.0);
            }
            for w in &mut self.viz_wave {
                *w *= (1.0 - dt * 8.0).max(0.0);
            }
        }

        switched_track
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.stop_sink();
    }
}

fn is_audio_path(p: &Path) -> bool {
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    detect_audio_extension(&ext).is_some()
}

pub struct AudioViewerActions {
    pub switched_track: Option<PathBuf>,
}

/// Render the sleek UFO-Neo Music Player Stage (Album Art, Track Title, Live Spectrum/Waveform, Scrubber).
pub fn render_audio_viewer(
    ui: &mut Ui,
    player: &mut AudioPlayer,
    p: &Palette,
) -> AudioViewerActions {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.05);
    let switched_track = player.tick(dt);
    if player.playing {
        ui.ctx().request_repaint();
    }

    // Upload embedded album art texture once
    if player.cover_tex.is_none() {
        if let Some((w, h, ref rgba)) = player.cover_rgba {
            let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba);
            player.cover_tex = Some(ui.ctx().load_texture(
                format!("ufo_album_art_{}", player.path.display()),
                ci,
                TextureOptions::LINEAR,
            ));
        }
    }

    let avail = ui.available_rect_before_wrap();
    let painter = ui.painter_at(avail);

    // Subtle atmospheric studio backdrop
    painter.rect_filled(avail, CornerRadius::ZERO, p.bg_canvas);

    let center_x = avail.center().x;
    let max_stage_w = (avail.width() - 48.0).clamp(240.0, 860.0);
    let stage_top = avail.top() + (avail.height() * 0.08).clamp(16.0, 56.0);

    // 1. Top Stage: Album Art (or spinning geometric vinyl disc) + Track Info
    let art_size = (avail.height() * 0.34).clamp(110.0, 220.0).min(max_stage_w * 0.36);
    let art_rect = Rect::from_center_size(
        Pos2::new(center_x, stage_top + art_size * 0.5),
        Vec2::splat(art_size),
    );

    let disc_resp = ui
        .interact(
            art_rect,
            egui::Id::new(("ufo_audio_disc_scrub", &player.path)),
            Sense::drag(),
        )
        .on_hover_cursor(if player.disc_drag_angle.is_some() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });

    let c = art_rect.center();
    let dur_for_disc = player.info.duration_secs.max(1.0);
    if disc_resp.dragged() {
        if let Some(pos) = disc_resp.interact_pointer_pos() {
            let cur_ang = (pos.y - c.y).atan2(pos.x - c.x);
            if let Some(prev_ang) = player.disc_drag_angle {
                let mut d_ang = cur_ang - prev_ang;
                if d_ang > std::f32::consts::PI {
                    d_ang -= std::f32::consts::TAU;
                } else if d_ang < -std::f32::consts::PI {
                    d_ang += std::f32::consts::TAU;
                }
                player.disc_angle = (player.disc_angle + d_ang).rem_euclid(std::f32::consts::TAU);
                // 1 full clockwise revolution = +18s, anticlockwise = -18s
                let base_t = player.scrub_preview_secs.unwrap_or(player.position_secs);
                let delta_secs = (d_ang as f64 / std::f64::consts::TAU) * 18.0;
                player.scrub_preview_secs = Some((base_t + delta_secs).clamp(0.0, dur_for_disc));
            }
            player.disc_drag_angle = Some(cur_ang);
        }
        ui.ctx().request_repaint();
    } else if disc_resp.drag_stopped() {
        player.disc_drag_angle = None;
        if let Some(target) = player.scrub_preview_secs.take() {
            player.seek_to(target);
        }
    } else {
        player.disc_drag_angle = None;
    }

    if let Some(preview_t) = player.scrub_preview_secs {
        if player.disc_drag_angle.is_some() {
            track_tooltip(&disc_resp, &format!("SCRUB CD → {}", format_timecode(preview_t)));
        }
    } else {
        track_tooltip(&disc_resp, "ROTATE CD CLOCKWISE / ANTICLOCKWISE TO SEEK");
    }

    if let Some(ref tex) = player.cover_tex {
        paint_chamfered_frame(
            &painter,
            art_rect.expand(6.0),
            16.0,
            p.bg_surface,
            Stroke::new(if player.disc_drag_angle.is_some() { 2.4_f32 } else { 1.5_f32 }, p.accent),
        );
        painter.image(
            tex.id(),
            art_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        // Sleek interactive UFO-Neo geometric CD/vinyl disc (spin with cursor to seek!)
        let r = art_size * 0.48;
        let spinning = player.disc_drag_angle.is_some();
        painter.circle_filled(c, r, p.bg_surface);
        painter.circle_stroke(c, r, Stroke::new(if spinning { 2.6_f32 } else { 1.8_f32 }, p.accent));
        for ring in [0.82f32, 0.66, 0.50, 0.34] {
            painter.circle_stroke(c, r * ring, Stroke::new(0.8_f32, p.border_subtle));
        }
        // Rotating accent marker arm
        let a = player.disc_angle;
        let p1 = Pos2::new(c.x + a.cos() * r * 0.36, c.y + a.sin() * r * 0.36);
        let p2 = Pos2::new(c.x + a.cos() * r * 0.86, c.y + a.sin() * r * 0.86);
        painter.line_segment([p1, p2], Stroke::new(if spinning { 3.0_f32 } else { 2.2_f32 }, p.accent));
        painter.circle_filled(c, r * 0.22, p.accent);
        painter.circle_filled(c, r * 0.07, p.bg_canvas);
    }

    // Track Title & Artist / Album
    let title_y = art_rect.bottom() + 26.0;
    let display_title = player
        .info
        .title
        .clone()
        .unwrap_or_else(|| {
            player
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("AUDIO TRACK")
                .to_string()
        })
        .to_uppercase();
    let display_sub = match (&player.info.artist, &player.info.album) {
        (Some(a), Some(al)) => format!("{}  //  {}", a.to_uppercase(), al.to_uppercase()),
        (Some(a), None) => a.to_uppercase(),
        (None, Some(al)) => al.to_uppercase(),
        (None, None) => format!(
            "{} · {} HZ · {} CH",
            player.info.audio_codec.as_deref().unwrap_or("AUDIO"),
            player.info.sample_rate.max(44100),
            player.info.channels.max(2)
        ),
    };

    painter.text(
        Pos2::new(center_x, title_y),
        egui::Align2::CENTER_TOP,
        display_title,
        display_font(20.0),
        p.text_primary,
    );
    painter.text(
        Pos2::new(center_x, title_y + 28.0),
        egui::Align2::CENTER_TOP,
        display_sub,
        FontId::monospace(11.5),
        p.accent_text,
    );

    if let Some(ref err) = player.error_msg {
        painter.text(
            Pos2::new(center_x, title_y + 52.0),
            egui::Align2::CENTER_TOP,
            err,
            FontId::monospace(11.0),
            Color32::from_rgb(255, 96, 96),
        );
    }

    // 2. Live Spectrum & Oscilloscope Visualizer Canvas
    let viz_top = title_y + 62.0;
    let viz_h = (avail.bottom() - viz_top - 92.0).clamp(72.0, 210.0);
    let viz_rect = Rect::from_min_size(
        Pos2::new(center_x - max_stage_w * 0.5, viz_top),
        Vec2::new(max_stage_w, viz_h),
    );
    paint_chamfered_frame(
        &painter,
        viz_rect,
        14.0,
        p.bg_surface,
        Stroke::new(1.0_f32, p.border_subtle),
    );

    let inner_viz = viz_rect.shrink2(Vec2::new(16.0, 14.0));
    let show_bars = matches!(player.viz_style, VizStyle::Bars | VizStyle::Dual);
    let show_wave = matches!(player.viz_style, VizStyle::Wave | VizStyle::Dual);

    if show_bars {
        let n = player.viz_bars.len();
        let slot_w = inner_viz.width() / n as f32;
        let bar_w = (slot_w * 0.66).max(2.0);
        for i in 0..n {
            let h = (player.viz_bars[i] * inner_viz.height()).max(2.0);
            let x = inner_viz.left() + i as f32 * slot_w + (slot_w - bar_w) * 0.5;
            let bar_rect = Rect::from_min_max(
                Pos2::new(x, inner_viz.bottom() - h),
                Pos2::new(x + bar_w, inner_viz.bottom()),
            );
            painter.rect_filled(bar_rect, CornerRadius::same(2), p.accent);

            let peak_y = inner_viz.bottom() - (player.viz_peaks[i] * inner_viz.height()).max(3.0);
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, peak_y - 2.0), Vec2::new(bar_w, 2.0)),
                CornerRadius::ZERO,
                p.text_primary,
            );
        }
    }

    if show_wave && player.viz_wave.len() >= 2 {
        let cy = inner_viz.center().y;
        let amp = inner_viz.height() * 0.42;
        let pts: Vec<Pos2> = player
            .viz_wave
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let t = i as f32 / (player.viz_wave.len() - 1) as f32;
                Pos2::new(
                    inner_viz.left() + t * inner_viz.width(),
                    (cy - s * amp).clamp(inner_viz.top(), inner_viz.bottom()),
                )
            })
            .collect();
        let wave_col = if show_bars {
            Color32::from_rgba_unmultiplied(
                p.text_primary.r(),
                p.text_primary.g(),
                p.text_primary.b(),
                180,
            )
        } else {
            p.accent
        };
        painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, wave_col)));
    }

    // 3. Interactive Timeline Scrubber right below visualizer
    let scrub_y = viz_rect.bottom() + 26.0;
    let scrub_rect = Rect::from_min_size(
        Pos2::new(viz_rect.left(), scrub_y),
        Vec2::new(viz_rect.width(), 22.0),
    );
    let scrub_resp = ui
        .interact(
            scrub_rect,
            egui::Id::new(("ufo_audio_scrub", &player.path)),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    track_tooltip(&scrub_resp, "CLICK OR DRAG TO SEEK");

    let dur = player.info.duration_secs.max(0.01);
    if scrub_resp.dragged() {
        if let Some(pos) = scrub_resp.interact_pointer_pos() {
            let new_frac = ((pos.x - scrub_rect.left()) / scrub_rect.width()).clamp(0.0, 1.0);
            player.scrub_preview_secs = Some(new_frac as f64 * dur);
        }
    } else if scrub_resp.drag_stopped() {
        if let Some(target) = player.scrub_preview_secs.take() {
            player.seek_to(target);
        }
    } else if scrub_resp.clicked() {
        if let Some(pos) = scrub_resp.interact_pointer_pos() {
            let new_frac = ((pos.x - scrub_rect.left()) / scrub_rect.width()).clamp(0.0, 1.0);
            player.scrub_preview_secs = None;
            player.seek_to(new_frac as f64 * dur);
        }
    }

    if let Some(hpos) = scrub_resp.hover_pos() {
        let hf = ((hpos.x - scrub_rect.left()) / scrub_rect.width().max(1.0)).clamp(0.0, 1.0);
        let hover_tc = format_timecode(hf as f64 * dur);
        crate::spring::track_tooltip(&scrub_resp, &format!("SEEK TO {}", hover_tc));
    } else {
        crate::spring::track_tooltip(&scrub_resp, "CLICK OR DRAG TO SEEK");
    }

    let shown_secs = player.scrub_preview_secs.unwrap_or(player.position_secs);
    let frac = (shown_secs / dur).clamp(0.0, 1.0) as f32;
    let active_scrub = scrub_resp.hovered() || scrub_resp.dragged();
    crate::theme::paint_morphing_stadium_bar(
        ui,
        egui::Id::new(("ufo_audio_thumb", ui.id())),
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

    // Timecodes below scrubber
    painter.text(
        Pos2::new(scrub_rect.left(), scrub_rect.bottom() + 4.0),
        egui::Align2::LEFT_TOP,
        format_timecode(shown_secs),
        FontId::monospace(11.0),
        p.text_secondary,
    );
    painter.text(
        Pos2::new(scrub_rect.right(), scrub_rect.bottom() + 4.0),
        egui::Align2::RIGHT_TOP,
        format_timecode(player.info.duration_secs),
        FontId::monospace(11.0),
        p.text_secondary,
    );

    AudioViewerActions { switched_track }
}

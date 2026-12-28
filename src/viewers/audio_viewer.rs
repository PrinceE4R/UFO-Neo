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

    pub fn to_config_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::One => "one",
            Self::All => "all",
        }
    }

    pub fn from_config_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Self::Off,
            "all" => Self::All,
            _ => Self::One,
        }
    }

    pub fn load_saved() -> Self {
        Self::from_config_str(&crate::theme::load_saved_loop_mode_str())
    }

    pub fn save(self) {
        crate::theme::save_loop_mode_str(self.to_config_str());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VizStyle {
    Dual,
    Bars,
    Wave,
    Mirror,
    Led,
    Dots,
}

impl VizStyle {
    pub const ALL: [Self; 6] = [
        Self::Dual,
        Self::Bars,
        Self::Wave,
        Self::Mirror,
        Self::Led,
        Self::Dots,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::Dual => Self::Bars,
            Self::Bars => Self::Wave,
            Self::Wave => Self::Mirror,
            Self::Mirror => Self::Led,
            Self::Led => Self::Dots,
            Self::Dots => Self::Dual,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dual => "DUAL VIZ",
            Self::Bars => "SPECTRUM",
            Self::Wave => "RIBBON",
            Self::Mirror => "MIRROR",
            Self::Led => "LED MATRIX",
            Self::Dots => "DOT PULSE",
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
    viz_agc_peak: f32,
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
            loop_mode: LoopMode::load_saved(),
            shuffle: false,
            viz_style: VizStyle::Dual,
            backend_label: "READY".to_string(),
            error_msg: init_err,
            cover_rgba,
            cover_tex: None,
            viz_bars: vec![0.0; 48],
            viz_peaks: vec![0.0; 48],
            viz_wave: vec![0.0; 128],
            viz_agc_peak: 0.35,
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

        // Update live visualizer bars & waveform from AudioVizTap using real log-spaced Goertzel spectrum + AGC
        self.tap.snapshot(&mut self.raw_samples);
        let n_bars = self.viz_bars.len();
        if self.playing && self.raw_samples.len() >= 128 {
            let win_len = self.raw_samples.len().min(512);
            let start = self.raw_samples.len() - win_len;
            let samples = &self.raw_samples[start..];
            let sr = 48_000.0_f32;
            let f_min = 48.0_f32;
            let f_max = 14_500.0_f32;
            let ratio = f_max / f_min;
            let inv_n = 1.0 / win_len as f32;

            // 1. Compute Hann-windowed Goertzel magnitudes across 48 logarithmic musical frequency bands
            let mut band_mags = [0.0_f32; 64];
            let mut frame_max = 0.0001_f32;
            for i in 0..n_bars.min(64) {
                let frac = i as f32 / (n_bars.saturating_sub(1).max(1)) as f32;
                let freq = f_min * ratio.powf(frac);
                let omega = std::f32::consts::TAU * freq / sr;
                let coeff = 2.0 * omega.cos();
                let mut s0;
                let mut s1 = 0.0_f32;
                let mut s2 = 0.0_f32;
                for (j, &x) in samples.iter().enumerate() {
                    // Hann window suppresses spectral leakage so individual bands move independently
                    let w = 0.5 * (1.0 - (std::f32::consts::TAU * j as f32 * inv_n).cos());
                    s0 = x * w + coeff * s1 - s2;
                    s2 = s1;
                    s1 = s0;
                }
                let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
                let mag = (power.sqrt() * inv_n * 2.0).max(0.0);
                // Gentle pink-noise tilt compensation so bass doesn't drown out mids/highs
                let tilt = 0.65 + frac * 1.45;
                let shaped = (mag * tilt).powf(0.68);
                band_mags[i] = shaped;
                if shaped > frame_max {
                    frame_max = shaped;
                }
            }

            // 2. Adaptive rolling peak (AGC) so both quiet & loud tracks breathe across 8%..88% without ceiling pinning
            if frame_max > self.viz_agc_peak {
                self.viz_agc_peak = self.viz_agc_peak * 0.72 + frame_max * 0.28;
            } else {
                self.viz_agc_peak = (self.viz_agc_peak * (1.0 - (dt * 0.55).min(0.15))).max(0.06);
            }
            let norm_div = (self.viz_agc_peak * 1.18).max(0.06);

            // 3. Soft-knee mapping + snappy attack / smooth gravity release
            for i in 0..n_bars.min(64) {
                let x = (band_mags[i] / norm_div).max(0.0);
                let target = (x / (1.0 + x * 0.35)).clamp(0.02, 0.94);
                let prev = self.viz_bars[i];
                let alpha = if target > prev {
                    (dt * 26.0).clamp(0.28, 0.65)
                } else {
                    (dt * 11.0).clamp(0.10, 0.32)
                };
                self.viz_bars[i] = prev + (target - prev) * alpha;
                if self.viz_bars[i] > self.viz_peaks[i] {
                    self.viz_peaks[i] = self.viz_bars[i];
                } else {
                    self.viz_peaks[i] = (self.viz_peaks[i] - dt * 0.55).max(self.viz_bars[i]);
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

    // 2. Live Spectrum & Oscilloscope Visualizer Canvas (click to cycle waveform style!)
    let viz_top = title_y + 62.0;
    let viz_h = (avail.bottom() - viz_top - 92.0).clamp(80.0, 224.0);
    let viz_rect = Rect::from_min_size(
        Pos2::new(center_x - max_stage_w * 0.5, viz_top),
        Vec2::new(max_stage_w, viz_h),
    );
    let viz_resp = ui
        .interact(
            viz_rect,
            egui::Id::new(("ufo_audio_viz_canvas", &player.path)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    track_tooltip(
        &viz_resp,
        &format!("VISUALIZER: {}  ·  CLICK TO SWITCH STYLE", player.viz_style.label()),
    );
    if viz_resp.clicked() {
        player.viz_style = player.viz_style.next();
    }

    paint_chamfered_frame(
        &painter,
        viz_rect,
        14.0,
        p.bg_surface,
        Stroke::new(
            if viz_resp.hovered() { 1.4_f32 } else { 1.0_f32 },
            if viz_resp.hovered() { p.accent_text } else { p.border_subtle },
        ),
    );

    let inner_viz = viz_rect.shrink2(Vec2::new(16.0, 14.0));
    let viz_col = p.accent_text;
    let viz_soft = Color32::from_rgba_unmultiplied(viz_col.r(), viz_col.g(), viz_col.b(), 65);
    let viz_mid = Color32::from_rgba_unmultiplied(viz_col.r(), viz_col.g(), viz_col.b(), 155);
    let grid_col = Color32::from_rgba_unmultiplied(
        p.border_subtle.r(),
        p.border_subtle.g(),
        p.border_subtle.b(),
        110,
    );

    // Subtle studio reference gridlines
    for frac_y in [0.25f32, 0.5, 0.75] {
        let gy = inner_viz.top() + inner_viz.height() * frac_y;
        painter.line_segment(
            [Pos2::new(inner_viz.left(), gy), Pos2::new(inner_viz.right(), gy)],
            Stroke::new(0.6_f32, grid_col),
        );
    }

    let n = player.viz_bars.len().max(1);
    let smoothed_bar = |i: usize| -> f32 {
        let prev = player.viz_bars[i.saturating_sub(1)];
        let cur = player.viz_bars[i];
        let next = player.viz_bars[(i + 1).min(n - 1)];
        (prev * 0.18 + cur * 0.64 + next * 0.18).clamp(0.02, 1.0)
    };

    match player.viz_style {
        VizStyle::Bars | VizStyle::Dual => {
            let slot_w = inner_viz.width() / n as f32;
            let bar_w = (slot_w * 0.64).max(2.0);
            for i in 0..n {
                let v = smoothed_bar(i);
                let h = (v * inner_viz.height()).max(2.0);
                let x = inner_viz.left() + i as f32 * slot_w + (slot_w - bar_w) * 0.5;
                // Soft outer halo behind active bar
                let glow_rect = Rect::from_min_max(
                    Pos2::new(x - 1.0, inner_viz.bottom() - h),
                    Pos2::new(x + bar_w + 1.0, inner_viz.bottom()),
                );
                painter.rect_filled(glow_rect, CornerRadius::same(3), viz_soft);

                // Two-tone bar body: softer base + crisp top highlight cap
                let bar_rect = Rect::from_min_max(
                    Pos2::new(x, inner_viz.bottom() - h),
                    Pos2::new(x + bar_w, inner_viz.bottom()),
                );
                let body_col = if matches!(player.viz_style, VizStyle::Dual) {
                    viz_mid
                } else {
                    viz_col
                };
                painter.rect_filled(bar_rect, CornerRadius::same(2), body_col);

                let cap_h = (h * 0.22).clamp(2.0, 10.0);
                let cap_rect = Rect::from_min_size(
                    Pos2::new(x, inner_viz.bottom() - h),
                    Vec2::new(bar_w, cap_h),
                );
                painter.rect_filled(cap_rect, CornerRadius::same(2), viz_col);

                let peak_y = inner_viz.bottom() - (player.viz_peaks[i] * inner_viz.height()).max(3.0);
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(x, peak_y - 2.0), Vec2::new(bar_w, 2.0)),
                    CornerRadius::same(1),
                    p.text_primary,
                );
            }
            if matches!(player.viz_style, VizStyle::Dual) && player.viz_wave.len() >= 2 {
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
                let glow_col = Color32::from_rgba_unmultiplied(
                    p.text_primary.r(),
                    p.text_primary.g(),
                    p.text_primary.b(),
                    55,
                );
                let core_col = Color32::from_rgba_unmultiplied(
                    p.text_primary.r(),
                    p.text_primary.g(),
                    p.text_primary.b(),
                    220,
                );
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(4.2_f32, glow_col)));
                painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, core_col)));
            }
        }
        VizStyle::Wave => {
            if player.viz_wave.len() >= 2 {
                let cy = inner_viz.center().y;
                let amp = inner_viz.height() * 0.45;
                let wlen = player.viz_wave.len();
                let pts: Vec<Pos2> = (0..wlen)
                    .map(|i| {
                        let s0 = player.viz_wave[i.saturating_sub(1)];
                        let s1 = player.viz_wave[i];
                        let s2 = player.viz_wave[(i + 1).min(wlen - 1)];
                        let smooth = s0 * 0.2 + s1 * 0.6 + s2 * 0.2;
                        let t = i as f32 / (wlen - 1) as f32;
                        Pos2::new(
                            inner_viz.left() + t * inner_viz.width(),
                            (cy - smooth * amp).clamp(inner_viz.top(), inner_viz.bottom()),
                        )
                    })
                    .collect();
                // Translucent vertical ribbon fill from curve to center baseline
                for seg in pts.windows(2) {
                    let a = seg[0];
                    let b = seg[1];
                    let poly = vec![
                        a,
                        b,
                        Pos2::new(b.x, cy),
                        Pos2::new(a.x, cy),
                    ];
                    painter.add(egui::Shape::convex_polygon(poly, viz_soft, Stroke::NONE));
                }
                // Secondary inverted echo wave
                let echo_pts: Vec<Pos2> = pts
                    .iter()
                    .map(|pt| Pos2::new(pt.x, cy + (cy - pt.y) * 0.42))
                    .collect();
                painter.add(egui::Shape::line(echo_pts, Stroke::new(1.2_f32, viz_mid)));
                // Bright primary ribbon stroke + glow
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(4.5_f32, viz_soft)));
                painter.add(egui::Shape::line(pts, Stroke::new(2.2_f32, viz_col)));
            }
        }
        VizStyle::Mirror => {
            let cy = inner_viz.center().y;
            let half_h = inner_viz.height() * 0.47;
            let slot_w = inner_viz.width() / n as f32;
            let bar_w = (slot_w * 0.62).max(2.0);
            painter.line_segment(
                [Pos2::new(inner_viz.left(), cy), Pos2::new(inner_viz.right(), cy)],
                Stroke::new(1.0_f32, p.border_strong),
            );
            for i in 0..n {
                let v = smoothed_bar(i);
                let h = (v * half_h).max(2.0);
                let x = inner_viz.left() + i as f32 * slot_w + (slot_w - bar_w) * 0.5;
                // Upper pulse
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x, cy - h), Pos2::new(x + bar_w, cy - 1.0)),
                    CornerRadius::same(2),
                    viz_col,
                );
                // Lower mirrored reflection
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x, cy + 1.0), Pos2::new(x + bar_w, cy + h * 0.85)),
                    CornerRadius::same(2),
                    viz_mid,
                );
                // Mirrored peak ticks
                let pk = (player.viz_peaks[i] * half_h).max(3.0);
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(x, cy - pk - 2.0), Vec2::new(bar_w, 2.0)),
                    CornerRadius::same(1),
                    p.text_primary,
                );
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(x, cy + pk * 0.85), Vec2::new(bar_w, 1.5)),
                    CornerRadius::same(1),
                    viz_soft,
                );
            }
        }
        VizStyle::Led => {
            let slot_w = inner_viz.width() / n as f32;
            let bar_w = (slot_w * 0.68).max(3.0);
            let rows = ((inner_viz.height() / 7.0) as usize).clamp(8, 22);
            let cell_step = inner_viz.height() / rows as f32;
            let cell_h = (cell_step * 0.64).max(2.0);
            let dim_led = Color32::from_rgba_unmultiplied(
                p.border_subtle.r(),
                p.border_subtle.g(),
                p.border_subtle.b(),
                75,
            );
            for i in 0..n {
                let v = smoothed_bar(i);
                let lit = ((v * rows as f32).round() as usize).min(rows);
                let peak_row = ((player.viz_peaks[i] * rows as f32).floor() as usize).min(rows.saturating_sub(1));
                let x = inner_viz.left() + i as f32 * slot_w + (slot_w - bar_w) * 0.5;
                for r in 0..rows {
                    let y = inner_viz.bottom() - (r as f32 + 1.0) * cell_step + (cell_step - cell_h) * 0.5;
                    let col = if r == peak_row && lit > 0 {
                        p.text_primary
                    } else if r < lit {
                        let ratio = r as f32 / rows as f32;
                        if ratio > 0.82 {
                            p.text_primary
                        } else if ratio > 0.5 {
                            viz_col
                        } else {
                            viz_mid
                        }
                    } else {
                        dim_led
                    };
                    painter.rect_filled(
                        Rect::from_min_size(Pos2::new(x, y), Vec2::new(bar_w, cell_h)),
                        CornerRadius::same(1),
                        col,
                    );
                }
            }
        }
        VizStyle::Dots => {
            let cy = inner_viz.center().y;
            let half_h = inner_viz.height() * 0.45;
            let slot_w = inner_viz.width() / n as f32;
            let mut top_pts = Vec::with_capacity(n);
            for i in 0..n {
                let v = smoothed_bar(i);
                let cx_i = inner_viz.left() + (i as f32 + 0.5) * slot_w;
                let h = (v * half_h).max(2.0);
                top_pts.push(Pos2::new(cx_i, cy - h));
                // Slender vertical stem
                painter.line_segment(
                    [Pos2::new(cx_i, cy - h), Pos2::new(cx_i, cy + h * 0.65)],
                    Stroke::new(1.2_f32, viz_soft),
                );
                // Glowing pill/orb at upper & lower tips
                let r_dot = (slot_w * 0.28).clamp(2.2, 4.6);
                painter.circle_filled(Pos2::new(cx_i, cy - h), r_dot, viz_col);
                painter.circle_filled(Pos2::new(cx_i, cy + h * 0.65), r_dot * 0.72, viz_mid);
                // Floating peak ring
                let pk_y = cy - (player.viz_peaks[i] * half_h).max(4.0);
                painter.circle_stroke(Pos2::new(cx_i, pk_y), r_dot * 0.8, Stroke::new(1.0_f32, p.text_primary));
            }
            if top_pts.len() >= 2 {
                painter.add(egui::Shape::line(top_pts, Stroke::new(1.2_f32, viz_mid)));
            }
        }
    }

    // Subtle style indicator tag in top-right corner of visualizer
    painter.text(
        Pos2::new(viz_rect.right() - 12.0, viz_rect.top() + 8.0),
        egui::Align2::RIGHT_TOP,
        format!("VIZ // {}", player.viz_style.label()),
        FontId::monospace(9.0),
        p.text_muted,
    );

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

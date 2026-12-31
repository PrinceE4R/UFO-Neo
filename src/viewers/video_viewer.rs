use crate::detector::detect_video_extension;
use crate::spring::track_tooltip;
use crate::theme::Palette;
use crate::viewers::audio_viewer::LoopMode;
use crate::viewers::media_probe::{
    active_subtitle_at, discover_sibling_playlist, extract_embedded_subtitles,
    find_sidecar_subtitles, find_tool, format_timecode, probe_media, silent_command,
    FfmpegPcmSource, MediaProbeInfo, SubtitleCue,
};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use rodio::{OutputStream, OutputStreamHandle, Sink};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Receiver},
    Arc, Mutex,
};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoScaleMode {
    Fit,
    Fill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrtMode {
    Off,
    ThemedCrt,
    PhosphorColor,
    Cctv,
}

impl CrtMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::ThemedCrt,
            Self::ThemedCrt => Self::PhosphorColor,
            Self::PhosphorColor => Self::Off,
            Self::Cctv => Self::ThemedCrt,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::ThemedCrt => "ALIEN CRT",
            Self::PhosphorColor => "COLOR CRT",
            Self::Cctv => "CCTV",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CrtConfig {
    pub mode: CrtMode,
    pub curvature: f32,  // 0.0..0.45 (slight fisheye barrel distortion)
    pub bloom: f32,      // 0.0..1.5  (themed phosphor bloom intensity)
    pub scanlines: f32,  // 0.0..1.0  (CRT scanline depth)
    pub chroma: f32,     // 0.0..1.0  (edge chromatic aberration)
    pub vignette: f32,   // 0.0..1.0  (tube edge darkening)
    pub animated_scanlines: bool, // Rolling CRT cathode refresh scanlines
    pub edge_glow: bool, // Optional outer drop-shadow edge glow (OFF by default)
}

impl Default for CrtConfig {
    fn default() -> Self {
        Self {
            mode: CrtMode::Off,
            curvature: 0.18,
            bloom: 0.85,
            scanlines: 0.38,
            chroma: 0.35,
            vignette: 0.55,
            animated_scanlines: true,
            edge_glow: false,
        }
    }
}

impl CrtConfig {
    /// Reset all CRT tuning sliders back to factory defaults while keeping active mode.
    pub fn reset_sliders(&mut self) {
        let mode = self.mode;
        *self = Self::default();
        self.mode = mode;
    }
}

/// Precomputed barrel-distortion UV lookup table (cached per resolution + curvature for 60fps CRT).
struct CrtLut {
    w: u32,
    h: u32,
    curvature_bits: u32,
    /// Per pixel: (src_x, src_y, vignette_gain_u8). src_x == u16::MAX means outside curved tube bezel.
    map: Vec<(u16, u16, u8)>,
}

impl CrtLut {
    fn build(w: u32, h: u32, curvature: f32) -> Self {
        let wu = w as usize;
        let hu = h as usize;
        let mut map = vec![(u16::MAX, 0u16, 0u8); wu * hu];
        let wf = w.max(1) as f32;
        let hf = h.max(1) as f32;
        let k = curvature.clamp(0.0, 0.55);

        for y in 0..hu {
            let ny = (y as f32 + 0.5) / hf * 2.0 - 1.0;
            let ny2 = ny * ny;
            let row = y * wu;
            for x in 0..wu {
                let nx = (x as f32 + 0.5) / wf * 2.0 - 1.0;
                let r2 = nx * nx + ny2;
                let warp = 1.0 + k * r2 + k * 0.25 * r2 * r2;
                let ux = nx * warp;
                let uy = ny * warp;

                // Rounded cathode-ray tube bezel edge
                let ax = ux.abs();
                let ay = uy.abs();
                let corner_r = 0.08 * (k * 4.0).clamp(0.2, 1.0);
                let dx = (ax - (1.0 - corner_r)).max(0.0);
                let dy = (ay - (1.0 - corner_r)).max(0.0);
                let outside = ax > 1.0 || ay > 1.0 || (dx * dx + dy * dy) > corner_r * corner_r;
                if outside {
                    // Soft curved phosphor ambient glow bleeding organically into the void
                    let ox = (ax - 1.0).max(0.0);
                    let oy = (ay - 1.0).max(0.0);
                    let dist = if dx > 0.0 && dy > 0.0 {
                        ((dx * dx + dy * dy).sqrt() - corner_r).max(0.0)
                    } else {
                        (ox * ox + oy * oy).sqrt()
                    };
                    let amb = ((-dist * 9.5).exp() * 255.0).clamp(0.0, 255.0) as u8;
                    map[row + x] = (u16::MAX, 0, amb);
                } else {
                    let sx = (((ux * 0.5 + 0.5) * wf).floor() as i32).clamp(0, w as i32 - 1) as u16;
                    let sy = (((uy * 0.5 + 0.5) * hf).floor() as i32).clamp(0, h as i32 - 1) as u16;
                    // Smooth glass vignette falloff near tube edges
                    let edge_fade = ((1.0 - ax.powi(6)).max(0.0) * (1.0 - ay.powi(6)).max(0.0))
                        .sqrt()
                        .clamp(0.0, 1.0);
                    let vig = (edge_fade * 255.0) as u8;
                    map[row + x] = (sx, sy, vig);
                }
            }
        }

        Self {
            w,
            h,
            curvature_bits: curvature.to_bits(),
            map,
        }
    }
}

struct DecodedFrame {
    pts_secs: f64,
    rgba: Vec<u8>,
}

struct VideoStreamWorker {
    rx: Receiver<DecodedFrame>,
    stop_flag: Arc<AtomicBool>,
    child_holder: Arc<Mutex<Option<Child>>>,
}

impl VideoStreamWorker {
    fn spawn(
        path: &Path,
        seek_secs: f64,
        out_w: u32,
        out_h: u32,
        fps: f32,
    ) -> Result<Self, String> {
        let ffmpeg = find_tool("ffmpeg").ok_or_else(|| {
            "FFMPEG NOT FOUND ON PATH — INSTALL FFMPEG FOR 100% VIDEO & MOVIE PLAYBACK".to_string()
        })?;

        // FilmCraft color-range fix: preserve full-range yuvj420p vs limited-range without crushing blacks
        let vf = format!("scale={}:{}:flags=lanczos:in_range=auto:out_range=full", out_w, out_h);
        let mut cmd = silent_command(&ffmpeg);
        cmd.args(["-v", "quiet"]);
        if seek_secs > 0.05 {
            cmd.args(["-ss", &format!("{:.3}", seek_secs)]);
        }
        cmd.arg("-i").arg(path).args([
            "-an",
            "-sn",
            "-map",
            "0:v:0",
            "-vf",
            &vf,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("FAILED TO SPAWN FFMPEG VIDEO DECODER: {}", e))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "FAILED TO CAPTURE FFMPEG VIDEO STDOUT".to_string())?;

        let child_holder = Arc::new(Mutex::new(Some(child)));
        let child_for_thread = Arc::clone(&child_holder);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_thread = Arc::clone(&stop_flag);
        let (tx, rx) = mpsc::sync_channel::<DecodedFrame>(8);
        let frame_bytes = (out_w as usize) * (out_h as usize) * 4;
        // FilmCraft exact integer tick timebase (254,016,000,000 ticks/sec divides 23.976/29.97/59.94/48kHz cleanly)
        const TICKS_PER_SEC: u128 = 254_016_000_000;
        let ticks_per_frame: u128 = ((TICKS_PER_SEC as f64) / (fps.max(1.0) as f64)).round().max(1.0) as u128;
        let seek_ticks: u128 = (seek_secs.max(0.0) * (TICKS_PER_SEC as f64)).round() as u128;

        std::thread::spawn(move || {
            let mut frame_idx: u64 = 0;
            while !stop_for_thread.load(Ordering::Relaxed) {
                let mut buf = vec![0u8; frame_bytes];
                let mut read_so_far = 0usize;
                let mut eof = false;
                while read_so_far < frame_bytes {
                    if stop_for_thread.load(Ordering::Relaxed) {
                        eof = true;
                        break;
                    }
                    match stdout.read(&mut buf[read_so_far..]) {
                        Ok(0) => {
                            eof = true;
                            break;
                        }
                        Ok(n) => read_so_far += n,
                        Err(_) => {
                            eof = true;
                            break;
                        }
                    }
                }
                if eof || read_so_far < frame_bytes {
                    break;
                }
                let pts_ticks = seek_ticks.saturating_add((frame_idx as u128).saturating_mul(ticks_per_frame));
                let pts_secs = (pts_ticks as f64) / (TICKS_PER_SEC as f64);
                frame_idx += 1;
                if tx.send(DecodedFrame { pts_secs, rgba: buf }).is_err() {
                    break;
                }
            }
            if let Ok(mut guard) = child_for_thread.lock() {
                if let Some(mut c) = guard.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
        });

        Ok(Self {
            rx,
            stop_flag,
            child_holder,
        })
    }

    fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.child_holder.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

impl Drop for VideoStreamWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct VideoPlayer {
    pub path: PathBuf,
    pub info: MediaProbeInfo,
    pub playlist: Vec<PathBuf>,
    pub playlist_idx: usize,
    pub folder_search_open: bool,
    pub folder_search_query: String,
    pub out_w: u32,
    pub out_h: u32,
    pub playing: bool,
    pub position_secs: f64,
    pub scrub_preview_secs: Option<f64>,
    pub volume: f32,
    pub muted: bool,
    pub speed: f32,
    pub loop_mode: LoopMode,
    pub scale_mode: VideoScaleMode,
    pub crt: CrtConfig,
    pub active_audio_track: usize,
    pub subtitles_enabled: bool,
    pub active_sub_track: Option<usize>,
    pub external_sub_name: Option<String>,
    pub subtitle_cues: Vec<SubtitleCue>,
    pub error_msg: Option<String>,
    pub ffmpeg_missing: bool,

    // Framebuffers & Texture
    raw_frame: Option<Vec<u8>>,
    raw_frame_dirty: bool,
    frame_dirty: bool,
    last_crt_key: (u8, u32, u32, u32, u32, u32, bool, Color32, Color32),
    crt_lut: Option<CrtLut>,
    crt_gpu: Option<crate::viewers::video_crt_wgpu::VideoCrtWgpuRenderer>,
    pub video_tex: Option<TextureHandle>,

    // Workers & Exact A/V Sync Clock
    video_worker: Option<VideoStreamWorker>,
    pending_frame: Option<DecodedFrame>,
    _audio_stream: Option<OutputStream>,
    audio_handle: Option<OutputStreamHandle>,
    audio_sink: Option<Sink>,
    seek_base_secs: f64,
    audio_samples_played: Option<Arc<AtomicU64>>,
    last_tick: Instant,
    flicker_phase: f32,
    scanline_phase: f32,
}

impl VideoPlayer {
    pub fn open(path: &Path) -> Self {
        Self::open_at(path, None, false)
    }

    pub fn open_at(path: &Path, seek_secs: Option<f64>, start_paused: bool) -> Self {
        let ffmpeg_missing = find_tool("ffmpeg").is_none();
        let info = probe_media(path).unwrap_or_else(|| {
            let mut d = MediaProbeInfo::default();
            d.width = 1280;
            d.height = 720;
            d.fps = 24.0;
            d
        });

        let (out_w, out_h) = compute_decode_dims(info.width, info.height);
        let playlist = discover_sibling_playlist(path, crate::detector::is_media_extension);
        let playlist_idx = playlist.iter().position(|p| p == path).unwrap_or(0);

        // Load sidecar .srt/.vtt subtitles first, else first embedded text subtitle track
        let mut subtitle_cues = find_sidecar_subtitles(path);
        let mut active_sub_track = None;
        if subtitle_cues.is_empty() && !ffmpeg_missing {
            if let Some(first_text) = info.subtitle_tracks.iter().find(|s| s.is_text) {
                subtitle_cues = extract_embedded_subtitles(path, first_text.sub_ord);
                if !subtitle_cues.is_empty() {
                    active_sub_track = Some(first_text.sub_ord);
                }
            }
        }

        let (_audio_stream, audio_handle) = match OutputStream::try_default() {
            Ok((st, h)) => (Some(st), Some(h)),
            Err(_) => (None, None),
        };

        let mut player = Self {
            path: path.to_path_buf(),
            info,
            playlist,
            playlist_idx,
            folder_search_open: false,
            folder_search_query: String::new(),
            out_w,
            out_h,
            playing: false,
            position_secs: 0.0,
            scrub_preview_secs: None,
            volume: 0.85,
            muted: false,
            speed: 1.0,
            loop_mode: LoopMode::load_saved(),
            scale_mode: VideoScaleMode::Fit,
            crt: CrtConfig::default(),
            active_audio_track: 0,
            subtitles_enabled: !subtitle_cues.is_empty(),
            active_sub_track,
            external_sub_name: None,
            subtitle_cues,
            error_msg: if ffmpeg_missing {
                Some("FFMPEG NOT DETECTED — INSTALL FFMPEG FOR 100% VIDEO PLAYBACK".to_string())
            } else {
                None
            },
            ffmpeg_missing,
            raw_frame: None,
            raw_frame_dirty: true,
            frame_dirty: true,
            last_crt_key: (0, 0, 0, 0, 0, 0, false, Color32::TRANSPARENT, Color32::TRANSPARENT),
            crt_lut: None,
            crt_gpu: None,
            video_tex: None,
            video_worker: None,
            pending_frame: None,
            _audio_stream,
            audio_handle,
            audio_sink: None,
            seek_base_secs: 0.0,
            audio_samples_played: None,
            last_tick: Instant::now(),
            flicker_phase: 0.0,
            scanline_phase: 0.0,
        };

        if !ffmpeg_missing {
            let start_pos = seek_secs.unwrap_or(0.0).max(0.0);
            player.start_from(start_pos, !start_paused);
        }
        player
    }

    pub fn load_video(&mut self, new_path: &Path) {
        self.stop_workers();
        self.path = new_path.to_path_buf();
        self.info = probe_media(new_path).unwrap_or_else(|| {
            let mut d = MediaProbeInfo::default();
            d.width = 1280;
            d.height = 720;
            d.fps = 24.0;
            d
        });
        let (ow, oh) = compute_decode_dims(self.info.width, self.info.height);
        self.out_w = ow;
        self.out_h = oh;
        self.playlist = discover_sibling_playlist(new_path, crate::detector::is_media_extension);
        self.playlist_idx = self
            .playlist
            .iter()
            .position(|p| p == new_path)
            .unwrap_or(0);
        self.active_audio_track = 0;
        self.subtitle_cues = find_sidecar_subtitles(new_path);
        self.active_sub_track = None;
        if self.subtitle_cues.is_empty() && !self.ffmpeg_missing {
            if let Some(first_text) = self.info.subtitle_tracks.iter().find(|s| s.is_text) {
                self.subtitle_cues = extract_embedded_subtitles(new_path, first_text.sub_ord);
                if !self.subtitle_cues.is_empty() {
                    self.active_sub_track = Some(first_text.sub_ord);
                }
            }
        }
        self.subtitles_enabled = !self.subtitle_cues.is_empty();
        self.raw_frame = None;
        self.video_tex = None;
        self.crt_lut = None;
        self.position_secs = 0.0;
        if !self.ffmpeg_missing {
            self.start_from(0.0, true);
        }
    }

    pub fn stop_workers(&mut self) {
        if let Some(w) = self.video_worker.take() {
            w.stop();
        }
        self.pending_frame = None;
        if let Some(sink) = self.audio_sink.take() {
            sink.stop();
        }
        self.audio_samples_played = None;
        self.playing = false;
    }

    pub fn start_from(&mut self, seek_secs: f64, autoplay: bool) {
        self.stop_workers();
        let clamped = if self.info.duration_secs > 0.0 {
            seek_secs.clamp(0.0, (self.info.duration_secs - 0.1).max(0.0))
        } else {
            seek_secs.max(0.0)
        };

        // Spawn video frame decoder
        match VideoStreamWorker::spawn(
            &self.path,
            clamped,
            self.out_w,
            self.out_h,
            self.info.fps.max(1.0),
        ) {
            Ok(worker) => {
                // Pull the first frame immediately if ready so paused seeks show the new frame!
                if let Ok(first) = worker.rx.recv_timeout(std::time::Duration::from_millis(320)) {
                    self.raw_frame = Some(first.rgba);
                    self.raw_frame_dirty = true;
                    self.frame_dirty = true;
                }
                self.video_worker = Some(worker);
                self.error_msg = None;
            }
            Err(e) => {
                self.error_msg = Some(e);
                return;
            }
        }

        // Spawn synchronized audio stream if the file has an audio track
        let has_audio = !self.info.audio_tracks.is_empty() || self.info.audio_codec.is_some();
        if has_audio {
            if let Some(ref handle) = self.audio_handle {
                if let Ok(sink) = Sink::try_new(handle) {
                    let track_ord = if self.info.audio_tracks.is_empty() {
                        None
                    } else {
                        Some(self.active_audio_track.min(self.info.audio_tracks.len() - 1))
                    };
                    if let Ok(src) = FfmpegPcmSource::spawn(&self.path, clamped, track_ord, 48_000) {
                        self.audio_samples_played = Some(src.played_samples_handle());
                        sink.append(src);
                        sink.set_volume(if self.muted { 0.0 } else { self.volume });
                        sink.set_speed(self.speed);
                        if !autoplay {
                            sink.pause();
                        }
                        self.audio_sink = Some(sink);
                    }
                }
            }
        }

        self.seek_base_secs = clamped;
        self.position_secs = clamped;
        self.scrub_preview_secs = None;
        self.playing = autoplay;
        self.last_tick = Instant::now();
    }

    pub fn toggle_play(&mut self) {
        if self.ffmpeg_missing {
            return;
        }
        if self.video_worker.is_none() {
            self.start_from(self.position_secs, true);
            return;
        }
        self.playing = !self.playing;
        self.last_tick = Instant::now();
        if let Some(ref sink) = self.audio_sink {
            if self.playing {
                sink.play();
            } else {
                sink.pause();
            }
        }
    }

    pub fn seek_to(&mut self, secs: f64) {
        if self.ffmpeg_missing {
            return;
        }
        let was_playing = self.playing;
        self.start_from(secs, was_playing);
    }

    pub fn seek_relative(&mut self, delta: f64) {
        self.seek_to(self.position_secs + delta);
    }

    pub fn apply_volume(&mut self) {
        if let Some(ref sink) = self.audio_sink {
            sink.set_volume(if self.muted { 0.0 } else { self.volume });
        }
    }

    pub fn apply_speed(&mut self) {
        if let Some(ref sink) = self.audio_sink {
            sink.set_speed(self.speed);
        }
    }

    pub fn switch_audio_track(&mut self, ord: usize) {
        if ord != self.active_audio_track {
            self.active_audio_track = ord;
            let pos = self.position_secs;
            let play = self.playing;
            self.start_from(pos, play);
        }
    }

    pub fn switch_subtitle_track(&mut self, ord: Option<usize>) {
        self.active_sub_track = ord;
        self.external_sub_name = None;
        match ord {
            Some(o) => {
                self.subtitle_cues = extract_embedded_subtitles(&self.path, o);
                self.subtitles_enabled = !self.subtitle_cues.is_empty();
            }
            None => {
                self.subtitles_enabled = false;
            }
        }
    }

    pub fn load_external_subtitle_file(&mut self, sub_path: &Path) {
        let cues = crate::viewers::media_probe::parse_subtitle_file(sub_path);
        if !cues.is_empty() {
            self.subtitle_cues = cues;
            self.active_sub_track = None;
            self.external_sub_name = sub_path
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string());
            self.subtitles_enabled = true;
        }
    }

    pub fn next_video(&mut self) -> Option<PathBuf> {
        if self.playlist.len() <= 1 {
            return None;
        }
        let next_idx = (self.playlist_idx + 1) % self.playlist.len();
        let p = self.playlist[next_idx].clone();
        self.load_video(&p);
        Some(p)
    }

    pub fn prev_video(&mut self) -> Option<PathBuf> {
        let dur = self.info.duration_secs;
        let finished = dur > 0.0 && self.position_secs >= (dur - 0.6).max(0.0);
        // YouTube-style Previous: if past 3 seconds OR finished, restart current video first!
        if self.position_secs > 3.0 || finished || self.playlist.len() <= 1 {
            self.start_from(0.0, true);
            return None;
        }
        let prev_idx = if self.playlist_idx == 0 {
            self.playlist.len() - 1
        } else {
            self.playlist_idx - 1
        };
        let p = self.playlist[prev_idx].clone();
        self.load_video(&p);
        Some(p)
    }

    fn pull_due_frames(&mut self, dt: f32) {
        if !self.playing {
            self.last_tick = Instant::now();
            return;
        }
        let elapsed = self.last_tick.elapsed().as_secs_f64();
        self.last_tick = Instant::now();

        // Master playback clock: lock directly to hardware-paced audio samples when audio is active!
        // This guarantees exact 1.00x speed and 0ms lip-sync regardless of 60Hz/120Hz/144Hz monitor refresh rate.
        let mut audio_clock_active = false;
        if let Some(ref counter) = self.audio_samples_played {
            let played = counter.load(Ordering::Relaxed);
            if played > 0 {
                // Stereo 48kHz PCM: played/2 frames = exact elapsed audio seconds
                let audio_secs = self.seek_base_secs + (played / 2) as f64 / 48_000.0;
                self.position_secs = audio_secs;
                audio_clock_active = true;
            }
        }
        if !audio_clock_active {
            self.position_secs += elapsed * self.speed as f64;
        }

        self.flicker_phase = (self.flicker_phase + dt * 19.0) % std::f32::consts::TAU;

        // Strictly gate frame presentation by PTS: NEVER display a future frame early!
        let mut latest_rgba: Option<Vec<u8>> = None;
        let mut disconnected = false;
        for _ in 0..8 {
            if self.pending_frame.is_none() {
                if let Some(ref worker) = self.video_worker {
                    match worker.rx.try_recv() {
                        Ok(frame) => {
                            self.pending_frame = Some(frame);
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                } else {
                    break;
                }
            }

            if let Some(ref pf) = self.pending_frame {
                if pf.pts_secs <= self.position_secs + 0.004 {
                    if let Some(due) = self.pending_frame.take() {
                        latest_rgba = Some(due.rgba);
                    }
                } else {
                    // Frame is in the future — keep it queued until clock reaches its PTS!
                    break;
                }
            }
        }

        if let Some(rgba) = latest_rgba {
            self.raw_frame = Some(rgba);
            self.raw_frame_dirty = true;
            self.frame_dirty = true;
        }
        if disconnected && self.pending_frame.is_none() {
            if self.info.duration_secs <= 0.0
                || self.position_secs >= self.info.duration_secs - 0.5
            {
                match self.loop_mode {
                    LoopMode::One => {
                        self.start_from(0.0, true);
                    }
                    LoopMode::All => {
                        if self.playlist.len() > 1 {
                            let _ = self.next_video();
                        } else {
                            self.start_from(0.0, true);
                        }
                    }
                    LoopMode::Off => {
                        self.playing = false;
                    }
                }
            }
        }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.stop_workers();
    }
}

fn compute_decode_dims(src_w: u32, src_h: u32) -> (u32, u32) {
    let w = if src_w == 0 { 1280 } else { src_w };
    let h = if src_h == 0 { 720 } else { src_h };
    let max_w = 1280.0f32;
    let max_h = 720.0f32;
    let scale = (max_w / w as f32).min(max_h / h as f32).min(1.0);
    let ow = (((w as f32 * scale).round() as u32).max(160) / 2) * 2;
    let oh = (((h as f32 * scale).round() as u32).max(90) / 2) * 2;
    (ow, oh)
}

fn is_video_path(p: &Path) -> bool {
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    detect_video_extension(&ext).is_some()
}

// ============================================================================
// Real-Time Multi-Threaded Themed Alien CRT Terminal Filter
// ============================================================================

/// Apply barrel fisheye distortion, themed phosphor color grading, 4x4 fast bright-pass bloom,
/// scanlines, edge chromatic fringing, and curved glass vignette in parallel across CPU cores.
fn apply_crt_filter_parallel(
    src: &[u8],
    w: u32,
    h: u32,
    cfg: &CrtConfig,
    lut: &CrtLut,
    flicker_phase: f32,
    scanline_phase: f32,
    p: &Palette,
) -> Vec<u8> {
    let wu = w as usize;
    let hu = h as usize;
    let mut dst = vec![0u8; wu * hu * 4];

    // 1. Fast 4x4 downsampled bright-pass bloom map (<0.3ms!)
    let bw = (wu / 4).max(1);
    let bh = (hu / 4).max(1);
    let mut bloom_a = vec![0.0f32; bw * bh];
    let mut bloom_b = vec![0.0f32; bw * bh];
    if cfg.bloom > 0.01 {
        for by in 0..bh {
            let sy = (by * 4 + 2).min(hu - 1);
            let srow = sy * wu * 4;
            let brow = by * bw;
            for bx in 0..bw {
                let sx = (bx * 4 + 2).min(wu - 1);
                let o = srow + sx * 4;
                let lum = (src[o] as f32 * 0.299
                    + src[o + 1] as f32 * 0.587
                    + src[o + 2] as f32 * 0.114)
                    * (1.0 / 255.0);
                // Extract bright highlights for glowing phosphor bloom
                bloom_a[brow + bx] = ((lum - 0.32) * 1.65).clamp(0.0, 1.0);
            }
        }
        // Horizontal 5-tap blur
        for by in 0..bh {
            let row = by * bw;
            for bx in 0..bw {
                let mut sum = 0.0f32;
                for dx in -2i32..=2 {
                    let ix = (bx as i32 + dx).clamp(0, bw as i32 - 1) as usize;
                    sum += bloom_a[row + ix];
                }
                bloom_b[row + bx] = sum * 0.2;
            }
        }
        // Vertical 5-tap blur
        for by in 0..bh {
            let row = by * bw;
            for bx in 0..bw {
                let mut sum = 0.0f32;
                for dy in -2i32..=2 {
                    let iy = (by as i32 + dy).clamp(0, bh as i32 - 1) as usize;
                    sum += bloom_b[iy * bw + bx];
                }
                bloom_a[row + bx] = sum * 0.2;
            }
        }
    }

    // Active Major (phosphor glow) & Minor (tube void) theme colors — live-reactive!
    let maj = [
        p.accent.r() as f32 / 255.0,
        p.accent.g() as f32 / 255.0,
        p.accent.b() as f32 / 255.0,
    ];
    let min_bg = [
        p.bg_canvas.r() as f32 / 255.0,
        p.bg_canvas.g() as f32 / 255.0,
        p.bg_canvas.b() as f32 / 255.0,
    ];
    let _canvas_rgb = [
        p.bg_canvas.r() as f32 / 255.0,
        p.bg_canvas.g() as f32 / 255.0,
        p.bg_canvas.b() as f32 / 255.0,
    ];

    let themed_only = cfg.mode == CrtMode::ThemedCrt;
    let bloom_gain = cfg.bloom;
    let scan_depth = cfg.scanlines;
    let chroma_px = (cfg.chroma * 4.5).round() as i32;
    let vig_strength = cfg.vignette;
    let flicker = 1.0 + 0.018 * flicker_phase.sin();

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16);
    let band_rows = (hu + threads - 1) / threads;
    let row_bytes = wu * 4;
    let lut_ref = &lut.map;
    let bloom_ref = &bloom_a;

    std::thread::scope(|scope| {
        for (band_idx, dst_band) in dst.chunks_mut(band_rows * row_bytes).enumerate() {
            let y_start = band_idx * band_rows;
            let y_end = (y_start + dst_band.len() / row_bytes).min(hu);
            scope.spawn(move || {
                for y in y_start..y_end {
                    let local_row = (y - y_start) * row_bytes;
                    let lut_row = y * wu;
                    // Crisp CRT scanlines + optional rolling animated cathode refresh wave
                    let base_scan = if cfg.animated_scanlines {
                        let wave = ((y as f32 * std::f32::consts::PI) + scanline_phase * 14.0).sin();
                        let s = 1.0 - scan_depth * (0.21 * (1.0 - wave));
                        // Subtle rolling vertical refresh hum bar
                        let ny = y as f32 / hu.max(1) as f32;
                        let bar_y = (scanline_phase * 0.35).fract();
                        let mut dbar = (ny - bar_y).abs();
                        if dbar > 0.5 { dbar = 1.0 - dbar; }
                        let hum = 1.0 + (-dbar * 22.0).exp() * 0.14 * scan_depth;
                        s * hum
                    } else if y % 2 == 1 {
                        1.0 - scan_depth * 0.42
                    } else {
                        1.0 + scan_depth * 0.08
                    };
                    let scan_mod = base_scan * flicker;

                    for x in 0..wu {
                        let d = local_row + x * 4;
                        let (sx, sy, vig_u8) = lut_ref[lut_row + x];
                        if sx == u16::MAX {
                            // Transparent out-of-bezel alpha so any canvas theme color shows seamlessly
                            let amb = if cfg.edge_glow && cfg.mode != CrtMode::Cctv {
                                ((vig_u8 as f32 * (1.0 / 255.0)) * (0.24 * bloom_gain.clamp(0.0, 1.5))).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            if amb > 0.004 {
                                dst_band[d] = (maj[0] * 255.0) as u8;
                                dst_band[d + 1] = (maj[1] * 255.0) as u8;
                                dst_band[d + 2] = (maj[2] * 255.0) as u8;
                                dst_band[d + 3] = (amb * 255.0) as u8;
                            } else {
                                dst_band[d] = 0;
                                dst_band[d + 1] = 0;
                                dst_band[d + 2] = 0;
                                dst_band[d + 3] = 0;
                            }
                            continue;
                        }

                        let sxi = sx as i32;
                        let syi = sy as usize;
                        let srow = syi * row_bytes;
                        let o = srow + (sx as usize) * 4;

                        // Subtle chromatic aberration shift near edges
                        let shift = if chroma_px > 0 {
                            let edge_t = ((x as f32 / wu as f32) * 2.0 - 1.0).abs();
                            ((chroma_px as f32 * edge_t).round() as i32).max(0)
                        } else {
                            0
                        };
                        let sx_l = (sxi - shift).clamp(0, wu as i32 - 1) as usize;
                        let sx_r = (sxi + shift).clamp(0, wu as i32 - 1) as usize;

                        let r_raw = src[srow + sx_r * 4] as f32 * (1.0 / 255.0);
                        let g_raw = src[o + 1] as f32 * (1.0 / 255.0);
                        let b_raw = src[srow + sx_l * 4 + 2] as f32 * (1.0 / 255.0);

                        // Sample blurred bright-pass bloom at distorted UV
                        let bx = (sx as usize / 4).min(bw - 1);
                        let by = (syi / 4).min(bh - 1);
                        let glow = bloom_ref[by * bw + bx] * bloom_gain;

                        let vig = 1.0 - vig_strength * (1.0 - vig_u8 as f32 * (1.0 / 255.0));

                        let (mut fr, mut fg, mut fb) = if cfg.mode == CrtMode::Cctv {
                            // Surveillance CCTV: high-contrast desaturated night-cam grade + sensor grain + interlacing
                            let lum = (r_raw * 0.299 + g_raw * 0.587 + b_raw * 0.114).clamp(0.0, 1.0);
                            let contrast = ((lum - 0.5) * 1.28 + 0.52).clamp(0.0, 1.0);
                            // Fast deterministic per-pixel static sensor grain
                            let seed = (x as u32)
                                .wrapping_mul(374761393)
                                .wrapping_add((y as u32).wrapping_mul(668265263))
                                .wrapping_add((flicker_phase * 97.0) as u32);
                            let hash = ((seed ^ (seed >> 13)).wrapping_mul(1274126177) >> 24) as f32 / 255.0;
                            let grain = (hash - 0.5) * 0.075;
                            let c = (contrast + grain).clamp(0.0, 1.0);
                            // Cool security-cam monochrome with faint green/cyan low-light tint
                            let r = (c * 0.88 + r_raw * 0.12) * 0.90 * scan_mod * vig;
                            let g = (c * 0.92 + g_raw * 0.08) * 1.03 * scan_mod * vig;
                            let b = (c * 0.88 + b_raw * 0.12) * 0.94 * scan_mod * vig;
                            (r, g, b)
                        } else if themed_only {
                            // Alien CRT Terminal: map luminance into Minor -> Major phosphor gradient + hot core
                            let lum = (r_raw * 0.299 + g_raw * 0.587 + b_raw * 0.114).clamp(0.0, 1.0);
                            // High-contrast cathode-ray phosphor curve
                            let ph = lum * 0.72 + lum.sqrt() * 0.28;
                            // Slight horizontal phosphor ghosting from shifted channels
                            let ghost = ((r_raw - b_raw).abs() * 0.22 * cfg.chroma).clamp(0.0, 0.25);
                            let hot = ((lum - 0.80) * 3.2).clamp(0.0, 1.0);
                            let mut r = min_bg[0] + (maj[0] - min_bg[0]) * ph + maj[0] * glow * 0.85 + hot * 0.45 + ghost * maj[0];
                            let mut g = min_bg[1] + (maj[1] - min_bg[1]) * ph + maj[1] * glow * 0.85 + hot * 0.45;
                            let mut b = min_bg[2] + (maj[2] - min_bg[2]) * ph + maj[2] * glow * 0.85 + hot * 0.45 - ghost * 0.1;
                            r *= scan_mod * vig;
                            g *= scan_mod * vig;
                            b *= scan_mod * vig;
                            (r, g, b)
                        } else {
                            // Phosphor Color CRT: keep movie colors + RGB fringing + themed Major bloom halo
                            let r = (r_raw + maj[0] * glow * 0.48) * scan_mod * vig;
                            let g = (g_raw + maj[1] * glow * 0.48) * scan_mod * vig;
                            let b = (b_raw + maj[2] * glow * 0.48) * scan_mod * vig;
                            (r, g, b)
                        };

                        fr = fr.clamp(0.0, 1.0);
                        fg = fg.clamp(0.0, 1.0);
                        fb = fb.clamp(0.0, 1.0);

                        dst_band[d] = (fr * 255.0) as u8;
                        dst_band[d + 1] = (fg * 255.0) as u8;
                        dst_band[d + 2] = (fb * 255.0) as u8;
                        dst_band[d + 3] = 255;
                    }
                }
            });
        }
    });

    dst
}

/// Render the Video / Movie Cinema Viewport with optional Themed Alien CRT Terminal Filter & Subtitles.
pub fn render_video_viewer(
    ui: &mut Ui,
    player: &mut VideoPlayer,
    wgpu_state: Option<&eframe::egui_wgpu::RenderState>,
    fullscreen: bool,
    p: &Palette,
) {
    let dt = ui.ctx().input(|i| i.unstable_dt).clamp(0.001, 0.05);
    player.pull_due_frames(dt);
    if player.crt.mode != CrtMode::Off && player.crt.animated_scanlines {
        player.scanline_phase = (player.scanline_phase + dt * 0.85) % 1000.0;
        player.frame_dirty = true;
        ui.ctx().request_repaint();
    } else if player.playing {
        ui.ctx().request_repaint();
    }

    let avail = ui.available_rect_before_wrap();
    let (_, resp) = ui.allocate_exact_size(avail.size(), Sense::click());
    let painter = ui.painter_at(avail);
    painter.rect_filled(avail, CornerRadius::ZERO, p.bg_canvas);

    // Handle missing FFmpeg gracefully with 1-click copyable install command
    if player.ffmpeg_missing {
        let box_rect = Rect::from_center_size(avail.center(), Vec2::new(480.0_f32.min(avail.width() - 32.0), 170.0));
        painter.rect(
            box_rect,
            CornerRadius::same(12),
            p.bg_surface,
            Stroke::new(1.5_f32, p.accent),
            StrokeKind::Inside,
        );
        painter.text(
            Pos2::new(box_rect.center().x, box_rect.top() + 34.0),
            egui::Align2::CENTER_CENTER,
            "FFMPEG REQUIRED FOR 100% VIDEO PLAYBACK",
            FontId::monospace(13.0),
            p.accent_text,
        );
        painter.text(
            Pos2::new(box_rect.center().x, box_rect.top() + 72.0),
            egui::Align2::CENTER_CENTER,
            "Windows: winget install Gyan.FFmpeg\nLinux: sudo apt install ffmpeg",
            FontId::monospace(11.5),
            p.text_primary,
        );
        painter.text(
            Pos2::new(box_rect.center().x, box_rect.bottom() - 28.0),
            egui::Align2::CENTER_CENTER,
            "Restart UFO Neo after installing FFmpeg (or drop ffmpeg.exe beside ufo-neo.exe)",
            FontId::proportional(11.5),
            p.text_secondary,
        );
        return;
    }

    // Check if CRT config or active theme colors changed so static paused frames update live!
    let crt_key = (
        player.crt.mode as u8,
        player.crt.curvature.to_bits(),
        player.crt.bloom.to_bits(),
        player.crt.scanlines.to_bits(),
        player.crt.chroma.to_bits(),
        player.crt.vignette.to_bits(),
        player.crt.edge_glow,
        p.accent,
        p.bg_canvas,
    );
    if player.last_crt_key != crt_key {
        player.last_crt_key = crt_key;
        player.frame_dirty = true;
    }

    // GPU-accelerated WGSL CRT / CCTV path (runs 100% on GPU, ~0% extra CPU!)
    let mut gpu_crt_tex_id: Option<egui::TextureId> = None;
    if player.crt.mode != CrtMode::Off {
        if let Some(rs) = wgpu_state {
            if player.raw_frame.is_some() {
                let renderer = player
                    .crt_gpu
                    .get_or_insert_with(|| crate::viewers::video_crt_wgpu::VideoCrtWgpuRenderer::new(rs));
                let upload = if player.raw_frame_dirty {
                    player.raw_frame.as_deref()
                } else {
                    None
                };
                gpu_crt_tex_id = renderer.render(
                    rs,
                    upload,
                    player.out_w,
                    player.out_h,
                    &player.crt,
                    player.flicker_phase,
                    player.scanline_phase,
                    p,
                );
                player.raw_frame_dirty = false;
                player.frame_dirty = false;
            }
        }
    }

    // Standard raw texture upload (or CPU fallback if WGPU state unavailable)
    if gpu_crt_tex_id.is_none() && (player.frame_dirty || player.video_tex.is_none()) {
        if let Some(ref raw) = player.raw_frame {
            let display_rgba = if player.crt.mode != CrtMode::Off {
                let need_lut = player.crt_lut.as_ref().map_or(true, |l| {
                    l.w != player.out_w
                        || l.h != player.out_h
                        || l.curvature_bits != player.crt.curvature.to_bits()
                });
                if need_lut {
                    player.crt_lut = Some(CrtLut::build(
                        player.out_w,
                        player.out_h,
                        player.crt.curvature,
                    ));
                }
                let lut = player.crt_lut.as_ref().unwrap();
                apply_crt_filter_parallel(
                    raw,
                    player.out_w,
                    player.out_h,
                    &player.crt,
                    lut,
                    player.flicker_phase,
                    player.scanline_phase,
                    p,
                )
            } else {
                raw.clone()
            };

            let ci = ColorImage::from_rgba_unmultiplied(
                [player.out_w as usize, player.out_h as usize],
                &display_rgba,
            );
            if let Some(ref mut tex) = player.video_tex {
                tex.set(ci, TextureOptions::LINEAR);
            } else {
                player.video_tex = Some(ui.ctx().load_texture(
                    format!("ufo_vid_{:?}", ui.id()),
                    ci,
                    TextureOptions::LINEAR,
                ));
            }
            player.raw_frame_dirty = false;
            player.frame_dirty = false;
        }
    }

    // Compute Fit or Fill rect inside this viewport / split pane!
    let vid_aspect = player.out_w as f32 / player.out_h.max(1) as f32;
    let avail_aspect = avail.width() / avail.height().max(1.0);
    let draw_size = match player.scale_mode {
        VideoScaleMode::Fit => {
            if avail_aspect > vid_aspect {
                Vec2::new(avail.height() * vid_aspect, avail.height())
            } else {
                Vec2::new(avail.width(), avail.width() / vid_aspect)
            }
        }
        VideoScaleMode::Fill => {
            if avail_aspect > vid_aspect {
                Vec2::new(avail.width(), avail.width() / vid_aspect)
            } else {
                Vec2::new(avail.height() * vid_aspect, avail.height())
            }
        }
    };
    let draw_rect = Rect::from_center_size(avail.center(), draw_size);

    if let Some(tex_id) = gpu_crt_tex_id.or_else(|| player.video_tex.as_ref().map(|t| t.id())) {
        let vid_painter = painter.with_clip_rect(avail);
        vid_painter.image(
            tex_id,
            draw_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    // CCTV Surveillance HUD overlay (corner viewfinder brackets, blinking REC, CAM-01, live timestamp)
    if player.crt.mode == CrtMode::Cctv {
        let hud = draw_rect.intersect(avail).shrink(18.0);
        if hud.width() > 140.0 && hud.height() > 90.0 {
            let hud_col = Color32::from_rgba_unmultiplied(230, 245, 232, 215);
            let hud_dim = Color32::from_rgba_unmultiplied(180, 210, 185, 165);
            let br = Stroke::new(1.5_f32, hud_dim);
            let arm = 18.0;
            // Four corner viewfinder L-brackets
            painter.line_segment([hud.left_top(), Pos2::new(hud.left() + arm, hud.top())], br);
            painter.line_segment([hud.left_top(), Pos2::new(hud.left(), hud.top() + arm)], br);
            painter.line_segment([hud.right_top(), Pos2::new(hud.right() - arm, hud.top())], br);
            painter.line_segment([hud.right_top(), Pos2::new(hud.right(), hud.top() + arm)], br);
            painter.line_segment([hud.left_bottom(), Pos2::new(hud.left() + arm, hud.bottom())], br);
            painter.line_segment([hud.left_bottom(), Pos2::new(hud.left(), hud.bottom() - arm)], br);
            painter.line_segment([hud.right_bottom(), Pos2::new(hud.right() - arm, hud.bottom())], br);
            painter.line_segment([hud.right_bottom(), Pos2::new(hud.right(), hud.bottom() - arm)], br);

            // Blinking red ● REC top-left
            let blink_on = ((ui.input(|i| i.time) * 2.0) as i64) % 2 == 0;
            if blink_on {
                painter.circle_filled(Pos2::new(hud.left() + 18.0, hud.top() + 18.0), 5.0, Color32::from_rgb(235, 45, 45));
            }
            painter.text(
                Pos2::new(hud.left() + 30.0, hud.top() + 18.0),
                egui::Align2::LEFT_CENTER,
                "REC  CAM-01 // LIVE",
                FontId::monospace(12.0),
                hud_col,
            );
            // Resolution & FPS top-right
            painter.text(
                Pos2::new(hud.right() - 12.0, hud.top() + 18.0),
                egui::Align2::RIGHT_CENTER,
                format!("{}x{}  {:.0}FPS", player.info.width, player.info.height, player.info.fps),
                FontId::monospace(11.0),
                hud_dim,
            );
            // Live wall-clock + timecode bottom-left
            let now_str = chrono::Local::now().format("%Y-%m-%d  %H:%M:%S").to_string();
            painter.text(
                Pos2::new(hud.left() + 14.0, hud.bottom() - 16.0),
                egui::Align2::LEFT_CENTER,
                format!("{}   TC {}", now_str, format_timecode(player.position_secs)),
                FontId::monospace(11.5),
                hud_col,
            );
        }
    }

    // Click canvas to toggle Play/Pause
    if resp.clicked() {
        player.toggle_play();
    }

    // Render active Subtitles (SRT / VTT / Embedded) cleanly at bottom of video frame
    if player.subtitles_enabled {
        if let Some(sub_text) = active_subtitle_at(&player.subtitle_cues, player.position_secs) {
            let sub_y = draw_rect.bottom().min(avail.bottom()) - if fullscreen { 76.0 } else { 32.0 };
            let galley = painter.layout(
                sub_text.to_string(),
                FontId::proportional(if fullscreen { 20.0 } else { 15.5 }),
                if player.crt.mode == CrtMode::ThemedCrt {
                    p.accent
                } else {
                    Color32::WHITE
                },
                (draw_rect.width() * 0.84).max(200.0),
            );
            let box_sz = galley.size() + Vec2::new(22.0, 12.0);
            let sub_rect = Rect::from_center_size(
                Pos2::new(avail.center().x, sub_y - box_sz.y * 0.5),
                box_sz,
            );
            painter.rect_filled(
                sub_rect,
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(0, 0, 0, 185),
            );
            painter.galley(
                Pos2::new(sub_rect.left() + 11.0, sub_rect.top() + 6.0),
                galley,
                Color32::WHITE,
            );
        }
    }

    // Auto-hiding bottom Cinema Scrubber HUD in F11 Fullscreen
    if fullscreen {
        let ptr = ui.ctx().input(|i| i.pointer.hover_pos());
        let near_bottom = ptr.map_or(false, |pos| {
            avail.contains(pos) && (avail.bottom() - pos.y) < 110.0
        });
        if near_bottom || !player.playing {
            let bar_w = (avail.width() - 64.0).clamp(260.0, 760.0);
            let bar_rect = Rect::from_center_size(
                Pos2::new(avail.center().x, avail.bottom() - 34.0),
                Vec2::new(bar_w, 40.0),
            );
            painter.rect(
                bar_rect,
                CornerRadius::same(20),
                Color32::from_rgba_unmultiplied(
                    p.bg_canvas.r(),
                    p.bg_canvas.g(),
                    p.bg_canvas.b(),
                    225,
                ),
                Stroke::new(1.2_f32, p.accent),
                StrokeKind::Inside,
            );

            // Play/Pause button on left of fullscreen cinema bar
            let play_rect = Rect::from_min_size(
                Pos2::new(bar_rect.left() + 8.0, bar_rect.top() + 5.0),
                Vec2::new(30.0, 30.0),
            );
            let play_resp = ui
                .interact(play_rect, egui::Id::new(("ufo_fs_vid_play", ui.id())), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            track_tooltip(&play_resp, if player.playing { "PAUSE (SPACE)" } else { "PLAY (SPACE)" });
            painter.text(
                play_rect.center(),
                egui::Align2::CENTER_CENTER,
                if player.playing {
                    egui_phosphor::regular::PAUSE
                } else {
                    egui_phosphor::regular::PLAY
                },
                FontId::proportional(16.0),
                p.accent,
            );
            if play_resp.clicked() {
                player.toggle_play();
            }

            // Scrubber bar inside fullscreen cinema HUD
            let scrub_rect = Rect::from_min_max(
                Pos2::new(bar_rect.left() + 48.0, bar_rect.top() + 10.0),
                Pos2::new(bar_rect.right() - 108.0, bar_rect.bottom() - 10.0),
            );
            let scrub_resp = ui
                .interact(
                    scrub_rect,
                    egui::Id::new(("ufo_fs_vid_scrub", ui.id())),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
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
            let active_s = scrub_resp.hovered() || scrub_resp.dragged();
            crate::theme::paint_morphing_stadium_bar(
                ui,
                egui::Id::new(("ufo_fs_vid_thumb", ui.id())),
                scrub_rect,
                frac,
                active_s,
                p.accent,
                if scrub_resp.dragged() { p.accent } else { p.text_primary },
                p.bg_canvas,
                p.bg_surface,
                p.border_subtle,
                false,
            );

            // Timecode on right
            painter.text(
                Pos2::new(bar_rect.right() - 14.0, bar_rect.center().y),
                egui::Align2::RIGHT_CENTER,
                format!(
                    "{} / {}",
                    format_timecode(shown_secs),
                    format_timecode(player.info.duration_secs)
                ),
                FontId::monospace(10.5),
                p.text_primary,
            );
        }
    }
}

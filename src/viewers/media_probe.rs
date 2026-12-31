use rodio::Source;
use serde::Deserialize;
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Create a `Command` that never flashes a console window on Windows.
pub fn silent_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Locate an executable (`ffmpeg` or `ffprobe`) beside the app binary, in `bin/`, or on `PATH`.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let exe_name = if cfg!(target_os = "windows") {
        format!("{}.exe", name)
    } else {
        name.to_string()
    };

    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            for cand in [dir.join(&exe_name), dir.join("bin").join(&exe_name)] {
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        let sep = if cfg!(target_os = "windows") { ';' } else { ':' };
        for dir in path_var.split(sep) {
            let cand = Path::new(dir).join(&exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }

    // Fallback: try invoking directly by name
    let probe = PathBuf::from(&exe_name);
    if silent_command(&probe)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_or(false, |s| s.success())
    {
        return Some(probe);
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct AudioTrackInfo {
    pub stream_index: usize,
    pub audio_ord: usize,
    pub codec: String,
    pub language: String,
    pub title: String,
    pub channels: u32,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Default)]
pub struct SubtitleTrackInfo {
    pub stream_index: usize,
    pub sub_ord: usize,
    pub codec: String,
    pub language: String,
    pub title: String,
    pub is_text: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MediaProbeInfo {
    pub duration_secs: f64,
    pub bitrate_kbps: u64,
    pub format_long: String,
    // Audio tags
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<String>,
    pub genre: Option<String>,
    pub audio_codec: Option<String>,
    pub sample_rate: u32,
    pub channels: u32,
    // Video info
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub video_codec: Option<String>,
    pub pix_fmt: Option<String>,
    pub audio_tracks: Vec<AudioTrackInfo>,
    pub subtitle_tracks: Vec<SubtitleTrackInfo>,
}

#[derive(Deserialize)]
struct FfprobeOut {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
    bit_rate: Option<String>,
    format_long_name: Option<String>,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct FfprobeSideData {
    rotation: Option<f64>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    index: Option<usize>,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    pix_fmt: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    duration: Option<String>,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
    #[serde(default)]
    side_data_list: Vec<FfprobeSideData>,
}

fn parse_fps_str(s: &str) -> Option<f32> {
    if let Some((a, b)) = s.split_once('/') {
        let num: f32 = a.parse().ok()?;
        let den: f32 = b.parse().ok()?;
        if den > 0.0 && num > 0.0 {
            let v = num / den;
            if v.is_finite() && v > 1.0 && v <= 240.0 {
                return Some(v);
            }
        }
    } else if let Ok(v) = s.parse::<f32>() {
        if v.is_finite() && v > 1.0 && v <= 240.0 {
            return Some(v);
        }
    }
    None
}

fn get_tag_ci(map: &std::collections::HashMap<String, String>, key: &str) -> Option<String> {
    for (k, v) in map {
        if k.eq_ignore_ascii_case(key) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Probe any audio or video file using `ffprobe` for exact metadata, tracks & duration.
pub fn probe_media(path: &Path) -> Option<MediaProbeInfo> {
    let ffprobe = find_tool("ffprobe")?;
    let out = silent_command(&ffprobe)
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let parsed: FfprobeOut = serde_json::from_slice(&out.stdout).ok()?;
    let mut info = MediaProbeInfo::default();

    if let Some(fmt) = parsed.format {
        if let Some(d) = fmt.duration.and_then(|s| s.parse::<f64>().ok()) {
            if d.is_finite() && d > 0.0 {
                info.duration_secs = d;
            }
        }
        if let Some(br) = fmt.bit_rate.and_then(|s| s.parse::<u64>().ok()) {
            info.bitrate_kbps = br / 1000;
        }
        if let Some(fl) = fmt.format_long_name {
            info.format_long = fl;
        }
        info.title = get_tag_ci(&fmt.tags, "title");
        info.artist = get_tag_ci(&fmt.tags, "artist")
            .or_else(|| get_tag_ci(&fmt.tags, "album_artist"));
        info.album = get_tag_ci(&fmt.tags, "album");
        info.year = get_tag_ci(&fmt.tags, "date").or_else(|| get_tag_ci(&fmt.tags, "year"));
        info.genre = get_tag_ci(&fmt.tags, "genre");
    }

    let mut audio_ord = 0usize;
    let mut sub_ord = 0usize;
    for st in parsed.streams {
        if info.duration_secs <= 0.0 {
            if let Some(d) = st.duration.as_deref().and_then(|s| s.parse::<f64>().ok()) {
                if d.is_finite() && d > 0.0 {
                    info.duration_secs = d;
                }
            } else if let Some(tag_dur) = get_tag_ci(&st.tags, "DURATION").or_else(|| {
                st.tags.iter().find_map(|(k, v)| {
                    if k.to_ascii_uppercase().starts_with("DURATION") && !v.trim().is_empty() {
                        Some(v.trim().to_string())
                    } else {
                        None
                    }
                })
            }) {
                if let Some(d) = parse_sub_timestamp(&tag_dur) {
                    if d.is_finite() && d > 0.0 {
                        info.duration_secs = d;
                    }
                }
            }
        }
        let ctype = st.codec_type.as_deref().unwrap_or("");
        let cname = st.codec_name.clone().unwrap_or_default();
        match ctype {
            "video" => {
                // Skip attached picture streams when probing main video dimensions
                let is_cover = matches!(cname.as_str(), "mjpeg" | "png" | "bmp")
                    && info.width > 0;
                if !is_cover && info.width == 0 {
                    let mut vw = st.width.unwrap_or(0);
                    let mut vh = st.height.unwrap_or(0);
                    let rot_deg = get_tag_ci(&st.tags, "rotate")
                        .and_then(|s| s.parse::<f64>().ok())
                        .or_else(|| st.side_data_list.iter().find_map(|sd| sd.rotation))
                        .unwrap_or(0.0);
                    let rot_norm = ((rot_deg.round() as i32).rem_euclid(360)).abs();
                    if rot_norm == 90 || rot_norm == 270 {
                        std::mem::swap(&mut vw, &mut vh);
                    }
                    info.width = vw;
                    info.height = vh;
                    info.video_codec = Some(cname.to_uppercase());
                    info.pix_fmt = st.pix_fmt.clone();
                    info.fps = st
                        .avg_frame_rate
                        .as_deref()
                        .and_then(parse_fps_str)
                        .or_else(|| st.r_frame_rate.as_deref().and_then(parse_fps_str))
                        .unwrap_or(24.0);
                }
            }
            "audio" => {
                let sr = st
                    .sample_rate
                    .as_deref()
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(48_000);
                let ch = st.channels.unwrap_or(2);
                if info.audio_codec.is_none() {
                    info.audio_codec = Some(cname.to_uppercase());
                    info.sample_rate = sr;
                    info.channels = ch;
                }
                if info.title.is_none() {
                    info.title = get_tag_ci(&st.tags, "title");
                }
                if info.artist.is_none() {
                    info.artist = get_tag_ci(&st.tags, "artist");
                }
                if info.album.is_none() {
                    info.album = get_tag_ci(&st.tags, "album");
                }
                info.audio_tracks.push(AudioTrackInfo {
                    stream_index: st.index.unwrap_or(0),
                    audio_ord,
                    codec: cname.to_uppercase(),
                    language: get_tag_ci(&st.tags, "language")
                        .unwrap_or_else(|| "UND".to_string())
                        .to_uppercase(),
                    title: get_tag_ci(&st.tags, "title").unwrap_or_default(),
                    channels: ch,
                    sample_rate: sr,
                });
                audio_ord += 1;
            }
            "subtitle" => {
                let is_text = matches!(
                    cname.as_str(),
                    "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text"
                );
                info.subtitle_tracks.push(SubtitleTrackInfo {
                    stream_index: st.index.unwrap_or(0),
                    sub_ord,
                    codec: cname.to_uppercase(),
                    language: get_tag_ci(&st.tags, "language")
                        .unwrap_or_else(|| "UND".to_string())
                        .to_uppercase(),
                    title: get_tag_ci(&st.tags, "title").unwrap_or_default(),
                    is_text,
                });
                sub_ord += 1;
            }
            _ => {}
        }
    }

    Some(info)
}

/// Extract embedded album art (PNG/JPEG) from an audio file via `ffmpeg` if available.
pub fn extract_embedded_cover_art(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let ffmpeg = find_tool("ffmpeg")?;
    let out = silent_command(&ffmpeg)
        .args(["-v", "quiet", "-i"])
        .arg(path)
        .args([
            "-an",
            "-map",
            "0:v:0",
            "-vframes",
            "1",
            "-vf",
            "scale='min(640,iw)':-1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let img = image::load_from_memory(&out.stdout).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((w, h, img.into_raw()))
}

// ============================================================================
// Subtitles (.srt / .vtt + embedded extraction via ffmpeg)
// ============================================================================

#[derive(Debug, Clone)]
pub struct SubtitleCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

pub fn parse_srt_or_vtt(content: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    let clean = content.replace('\r', "");
    for block in clean.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let ts_idx = lines.iter().position(|l| l.contains("-->"));
        let Some(ti) = ts_idx else { continue };
        let Some((lhs, rhs)) = lines[ti].split_once("-->") else {
            continue;
        };
        let Some(start) = parse_sub_timestamp(lhs.trim()) else {
            continue;
        };
        let rhs_clean = rhs.trim().split_whitespace().next().unwrap_or("");
        let Some(end) = parse_sub_timestamp(rhs_clean) else {
            continue;
        };
        let text_lines = &lines[ti + 1..];
        if text_lines.is_empty() {
            continue;
        }
        let joined = strip_html_tags(&text_lines.join("\n"));
        if !joined.trim().is_empty() {
            cues.push(SubtitleCue {
                start,
                end,
                text: joined.trim().to_string(),
            });
        }
    }
    cues
}

fn parse_sub_timestamp(s: &str) -> Option<f64> {
    let s = s.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let sec: f64 = parts[2].parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + sec)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let sec: f64 = parts[1].parse().ok()?;
            Some(m * 60.0 + sec)
        }
        _ => None,
    }
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    let mut in_brace = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            '{' => in_brace = true,
            '}' => in_brace = false,
            _ if !in_tag && !in_brace => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Auto-discover a sidecar `.srt` or `.vtt` file matching the video stem.
pub fn find_sidecar_subtitles(video_path: &Path) -> Vec<SubtitleCue> {
    for ext in ["srt", "vtt"] {
        let cand = video_path.with_extension(ext);
        if cand.is_file() {
            if let Ok(text) = std::fs::read_to_string(&cand) {
                let cues = parse_srt_or_vtt(&text);
                if !cues.is_empty() {
                    return cues;
                }
            }
        }
    }
    Vec::new()
}

/// Extract an embedded text subtitle stream to SRT via `ffmpeg`.
pub fn extract_embedded_subtitles(video_path: &Path, sub_ord: usize) -> Vec<SubtitleCue> {
    let Some(ffmpeg) = find_tool("ffmpeg") else {
        return Vec::new();
    };
    let map_arg = format!("0:s:{}", sub_ord);
    let Ok(out) = silent_command(&ffmpeg)
        .args(["-v", "quiet", "-i"])
        .arg(video_path)
        .args(["-map", &map_arg, "-f", "srt", "pipe:1"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_srt_or_vtt(&text)
}

pub fn active_subtitle_at(cues: &[SubtitleCue], t: f64) -> Option<&str> {
    for c in cues {
        if t >= c.start && t <= c.end {
            return Some(&c.text);
        }
    }
    None
}

// ============================================================================
// Live Audio Visualizer Tap + FFmpeg Streaming PCM Source for rodio
// ============================================================================

/// Thread-safe ring buffer of recent mono audio samples for live spectrum/waveform visualization.
#[derive(Clone)]
pub struct AudioVizTap {
    samples: Arc<Mutex<VecDeque<f32>>>,
    capacity: usize,
}

impl AudioVizTap {
    pub fn new(capacity: usize) -> Self {
        Self {
            samples: Arc::new(Mutex::new(VecDeque::with_capacity(capacity))),
            capacity,
        }
    }

    pub fn push_sample(&self, s: f32) {
        if let Ok(mut q) = self.samples.try_lock() {
            if q.len() >= self.capacity {
                q.pop_front();
            }
            q.push_back(s);
        }
    }

    pub fn snapshot(&self, out: &mut Vec<f32>) {
        out.clear();
        if let Ok(q) = self.samples.lock() {
            out.extend(q.iter().copied());
        }
    }

    pub fn clear(&self) {
        if let Ok(mut q) = self.samples.lock() {
            q.clear();
        }
    }
}

/// Wraps any `rodio::Source<Item = f32>` to tap samples into `AudioVizTap`.
pub struct TapSource<S> {
    inner: S,
    tap: AudioVizTap,
    channels: u16,
    frame_idx: usize,
}

impl<S: Source<Item = f32>> TapSource<S> {
    pub fn new(inner: S, tap: AudioVizTap) -> Self {
        let channels = inner.channels().max(1);
        Self {
            inner,
            tap,
            channels,
            frame_idx: 0,
        }
    }
}

impl<S: Source<Item = f32>> Iterator for TapSource<S> {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        let s = self.inner.next()?;
        if self.frame_idx % (self.channels as usize * 2) == 0 {
            self.tap.push_sample(s);
        }
        self.frame_idx = self.frame_idx.wrapping_add(1);
        Some(s)
    }
}

impl<S: Source<Item = f32>> Source for TapSource<S> {
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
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

/// Real-time streaming PCM `rodio::Source` backed by an `ffmpeg` subprocess piping `f32le` stereo @ 48 kHz.
/// Gives 100% format & codec support for EVERY audio & video container!
pub struct FfmpegPcmSource {
    rx: std::sync::mpsc::Receiver<Vec<f32>>,
    buf: Vec<f32>,
    pos: usize,
    sample_rate: u32,
    channels: u16,
    stop_flag: Arc<AtomicBool>,
    child_holder: Arc<Mutex<Option<Child>>>,
    played_samples: Arc<AtomicU64>,
}

impl FfmpegPcmSource {
    pub fn spawn(
        path: &Path,
        seek_secs: f64,
        audio_track_ord: Option<usize>,
        sample_rate: u32,
    ) -> Result<Self, String> {
        let ffmpeg = find_tool("ffmpeg")
            .ok_or_else(|| "FFmpeg not found on PATH (install FFmpeg for full audio/video codec support)".to_string())?;

        let mut cmd = silent_command(&ffmpeg);
        cmd.args(["-v", "quiet"]);
        if seek_secs > 0.05 {
            cmd.args(["-ss", &format!("{:.3}", seek_secs)]);
        }
        cmd.arg("-i").arg(path);
        if let Some(ord) = audio_track_ord {
            cmd.args(["-map", &format!("0:a:{}", ord)]);
        }
        cmd.args([
            "-vn",
            "-f",
            "f32le",
            "-ac",
            "2",
            "-ar",
            &sample_rate.to_string(),
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn ffmpeg audio decoder: {}", e))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to capture ffmpeg audio stdout".to_string())?;

        let child_holder = Arc::new(Mutex::new(Some(child)));
        let child_for_thread = Arc::clone(&child_holder);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_thread = Arc::clone(&stop_flag);
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<f32>>(24);

        std::thread::spawn(move || {
            let mut raw = vec![0u8; 16_384]; // 4096 f32 samples per chunk (~42ms stereo @ 48kHz)
            let mut leftover = Vec::<u8>::new();
            while !stop_for_thread.load(Ordering::Relaxed) {
                match stdout.read(&mut raw) {
                    Ok(0) => break,
                    Ok(n) => {
                        leftover.extend_from_slice(&raw[..n]);
                        let aligned = (leftover.len() / 4) * 4;
                        if aligned > 0 {
                            let mut floats = Vec::with_capacity(aligned / 4);
                            for chunk in leftover[..aligned].chunks_exact(4) {
                                floats.push(f32::from_le_bytes([
                                    chunk[0], chunk[1], chunk[2], chunk[3],
                                ]));
                            }
                            leftover.drain(..aligned);
                            if tx.send(floats).is_err() {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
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
            buf: Vec::new(),
            pos: 0,
            sample_rate,
            channels: 2,
            stop_flag,
            child_holder,
            played_samples: Arc::new(AtomicU64::new(0)),
        })
    }

    /// Thread-safe handle tracking exact interleaved PCM samples played so video stays locked to audio.
    pub fn played_samples_handle(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.played_samples)
    }
}

impl Drop for FfmpegPcmSource {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.child_holder.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

impl Iterator for FfmpegPcmSource {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(chunk) if !chunk.is_empty() => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                _ => return None,
            }
        }
        let v = self.buf[self.pos];
        self.pos += 1;
        self.played_samples.fetch_add(1, Ordering::Relaxed);
        Some(v)
    }
}

impl Source for FfmpegPcmSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Parse an external `.srt`, `.vtt`, `.ass`, or `.ssa` subtitle file into timed cues.
pub fn parse_subtitle_file(path: &Path) -> Vec<SubtitleCue> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "ass" || ext == "ssa" {
        let mut cues = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("Dialogue:") {
                let parts: Vec<&str> = rest.splitn(10, ',').collect();
                if parts.len() >= 10 {
                    if let (Some(start), Some(end)) = (
                        parse_sub_timestamp(parts[1].trim()),
                        parse_sub_timestamp(parts[2].trim()),
                    ) {
                        let text = strip_ass_tags(parts[9]);
                        if !text.is_empty() && end > start {
                            cues.push(SubtitleCue {
                                start,
                                end,
                                text,
                            });
                        }
                    }
                }
            }
        }
        cues.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
        cues
    } else {
        parse_srt_or_vtt(&raw)
    }
}

fn strip_ass_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_brace = false;
    for ch in s.chars() {
        if ch == '{' {
            in_brace = true;
        } else if ch == '}' {
            in_brace = false;
        } else if !in_brace {
            out.push(ch);
        }
    }
    out.replace("\\N", "\n").replace("\\n", "\n").trim().to_string()
}

/// Format seconds as `MM:SS` or `H:MM:SS`.
pub fn format_timecode(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

/// Discover sorted sibling files in the same directory matching a predicate.
pub fn discover_sibling_playlist(path: &Path, predicate: fn(&Path) -> bool) -> Vec<PathBuf> {
    let Some(dir) = path.parent() else {
        return vec![path.to_path_buf()];
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![path.to_path_buf()];
    };
    let mut list: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && predicate(p))
        .collect();
    list.sort_by(|a, b| {
        let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        an.cmp(&bn)
    });
    if list.is_empty() {
        list.push(path.to_path_buf());
    }
    list
}

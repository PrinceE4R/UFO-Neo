use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// File open request exchanged via CLI or loopback IPC, preserving optional media playback state.
#[derive(Debug, Clone)]
pub struct OpenRequest {
    pub path: PathBuf,
    pub seek_secs: Option<f64>,
    pub start_paused: bool,
}

impl OpenRequest {
    pub fn from_path(path: PathBuf) -> Self {
        Self {
            path,
            seek_secs: None,
            start_paused: false,
        }
    }
}

/// Directory storing lightweight loopback discovery files for running UFO-Neo instances.
fn instances_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("ufo-neo-instances");
    let _ = fs::create_dir_all(&dir);
    dir
}

struct InstanceEntry {
    file: PathBuf,
    timestamp_ms: u128,
    port: u16,
    is_primary: bool,
}

fn list_instances() -> Vec<InstanceEntry> {
    let dir = instances_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("inst") {
            continue;
        }
        let fname = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let ts = fname
            .split('_')
            .next()
            .and_then(|s| s.parse::<u128>().ok())
            .unwrap_or(u128::MAX);
        if let Ok(content) = fs::read_to_string(&p) {
            let mut lines = content.lines();
            if let Some(port) = lines.next().and_then(|s| s.trim().parse::<u16>().ok()) {
                let role = lines.next().unwrap_or("secondary").trim();
                entries.push(InstanceEntry {
                    file: p,
                    timestamp_ms: ts,
                    port,
                    is_primary: role == "primary",
                });
            }
        }
    }
    // Sort: primary first, then oldest (lowest timestamp_ms) first
    entries.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.timestamp_ms.cmp(&b.timestamp_ms))
    });
    entries
}

fn format_open_line(path: &Path, seek_secs: Option<f64>, start_paused: bool) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut line = format!("OPEN\t{}", abs.display());
    if let Some(s) = seek_secs {
        if s.is_finite() && s > 0.05 {
            line.push_str(&format!("\tSEEK={:.3}", s));
        }
    }
    if start_paused {
        line.push_str("\tPAUSED=1");
    }
    line.push('\n');
    line
}

fn parse_open_line(line: &str) -> Option<OpenRequest> {
    let rest = line.strip_prefix("OPEN\t")?;
    let mut parts = rest.split('\t');
    let raw_path = parts.next()?.trim();
    if raw_path.is_empty() {
        return None;
    }
    let mut seek_secs = None;
    let mut start_paused = false;
    for tok in parts {
        let tok = tok.trim();
        if let Some(v) = tok.strip_prefix("SEEK=") {
            if let Ok(s) = v.parse::<f64>() {
                if s.is_finite() && s >= 0.0 {
                    seek_secs = Some(s);
                }
            }
        } else if tok == "PAUSED=1" {
            start_paused = true;
        }
    }
    Some(OpenRequest {
        path: PathBuf::from(raw_path),
        seek_secs,
        start_paused,
    })
}

/// Try to forward `files` to the default (primary) instance, or if it was closed,
/// to the oldest still-running instance. Returns `true` if successfully handed off.
pub fn try_forward_to_existing_instance(files: &[OpenRequest]) -> bool {
    if files.is_empty() {
        return false;
    }
    let entries = list_instances();
    for inst in entries {
        let addr = format!("127.0.0.1:{}", inst.port);
        if let Ok(mut stream) = TcpStream::connect_timeout(
            &addr.parse().unwrap(),
            Duration::from_millis(120),
        ) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));
            let mut ok = true;
            for req in files {
                let line = format_open_line(&req.path, req.seek_secs, req.start_paused);
                if stream.write_all(line.as_bytes()).is_err() {
                    ok = false;
                    break;
                }
            }
            let _ = stream.flush();
            if ok {
                return true;
            }
        } else {
            // Stale instance file from a crashed/closed process — prune it
            let _ = fs::remove_file(&inst.file);
        }
    }
    false
}

/// Active loopback IPC server + automatic cleanup guard for a running UFO-Neo window.
pub struct InstanceServer {
    pub rx: Receiver<OpenRequest>,
    inst_file: Option<PathBuf>,
    port: u16,
}

impl InstanceServer {
    /// Start listening for incoming `"Open With"` file requests on localhost.
    /// `force_secondary` is true when spawned by tearing off a tab into a new window.
    pub fn start(force_secondary: bool) -> Self {
        let (tx, rx) = mpsc::channel::<OpenRequest>();

        // Fast path: when force_secondary is true (tab tear-off), skip probing existing
        // primary sockets synchronously so the new window launches immediately!
        let is_primary = if force_secondary {
            false
        } else {
            let existing = list_instances();
            let has_live_primary = existing.iter().any(|e| {
                e.is_primary
                    && TcpStream::connect_timeout(
                        &format!("127.0.0.1:{}", e.port).parse().unwrap(),
                        Duration::from_millis(60),
                    )
                    .is_ok()
            });
            !has_live_primary
        };

        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            return Self {
                rx,
                inst_file: None,
                port: 0,
            };
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let pid = std::process::id();
        let role = if is_primary { "primary" } else { "secondary" };
        let inst_file = instances_dir().join(format!("{:020}_{}_{}.inst", ts, pid, role));
        let _ = fs::write(&inst_file, format!("{}\n{}\n", port, role));

        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let reader = BufReader::new(stream);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(req) = parse_open_line(&line) {
                        let _ = tx.send(req);
                    }
                }
            }
        });

        Self {
            rx,
            inst_file: Some(inst_file),
            port,
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Returns true if at least one other live UFO-Neo window instance is currently running.
    pub fn has_other_instances(&self) -> bool {
        let entries = list_instances();
        entries.iter().any(|e| e.port != self.port)
    }
}

impl Drop for InstanceServer {
    fn drop(&mut self) {
        if let Some(ref f) = self.inst_file {
            let _ = fs::remove_file(f);
        }
    }
}

/// Spawn a detached new UFO-Neo window opening `file_path` asynchronously so the UI never stalls,
/// preserving optional media playback timestamp and paused state.
pub fn spawn_new_window_with_file(
    file_path: &Path,
    seek_secs: Option<f64>,
    start_paused: bool,
) -> Result<(), String> {
    if file_path.as_os_str().is_empty() {
        return Err("Empty file path".to_string());
    }
    let exe = std::env::current_exe().map_err(|e| format!("Cannot locate executable: {}", e))?;
    let path_owned = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    thread::spawn(move || {
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--new-window");
        if let Some(s) = seek_secs {
            if s.is_finite() && s > 0.05 {
                cmd.arg("--seek").arg(format!("{:.3}", s));
            }
        }
        if start_paused {
            cmd.arg("--paused");
        }
        cmd.arg(&path_owned)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = cmd.spawn();
    });
    Ok(())
}

/// Send a file tab back to the default (primary) or oldest other running UFO-Neo window,
/// preserving optional media playback timestamp and paused state.
pub fn send_file_to_oldest_other_instance(
    file_path: &Path,
    my_port: u16,
    seek_secs: Option<f64>,
    start_paused: bool,
) -> Result<(), String> {
    let entries = list_instances();
    for inst in entries {
        if inst.port == my_port {
            continue;
        }
        let addr = format!("127.0.0.1:{}", inst.port);
        if let Ok(mut stream) = TcpStream::connect_timeout(
            &addr.parse().unwrap(),
            Duration::from_millis(160),
        ) {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));
            let line = format_open_line(file_path, seek_secs, start_paused);
            if stream.write_all(line.as_bytes()).is_ok() {
                let _ = stream.flush();
                return Ok(());
            }
        } else {
            let _ = fs::remove_file(&inst.file);
        }
    }
    Err("No other running UFO-Neo window found".to_string())
}

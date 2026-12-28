use crate::viewers::pdf_viewer::{render_pdf_viewer, LoadedPdf, PdfViewOptions};
use crate::theme::{Palette, ThemeConfig};
use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke, TextureHandle, Ui};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeDocCategory {
    Word,
    PowerPoint,
    Excel,
}

pub enum OfficePdfStatus {
    Idle,
    Converting,
    Ready,
    Unavailable(String),
}

pub struct OfficePdfBridge {
    pub status: OfficePdfStatus,
    pub pdf: Option<LoadedPdf>,
    pub pdf_opts: PdfViewOptions,
    pub pdf_tex: Option<TextureHandle>,
    pub engine_used: String,
    rx: Option<Receiver<Result<(Vec<u8>, String), String>>>,
}

impl OfficePdfBridge {
    pub fn disabled() -> Self {
        Self {
            status: OfficePdfStatus::Idle,
            pdf: None,
            pdf_opts: PdfViewOptions::default(),
            pdf_tex: None,
            engine_used: String::new(),
            rx: None,
        }
    }

    pub fn spawn(path: &Path, cat: OfficeDocCategory) -> Self {
        let (tx, rx) = mpsc::channel();
        let src_path = path.to_path_buf();
        std::thread::spawn(move || {
            let res = convert_office_to_pdf_bytes(&src_path, cat);
            let _ = tx.send(res);
        });
        Self {
            status: OfficePdfStatus::Converting,
            pdf: None,
            pdf_opts: PdfViewOptions::default(),
            pdf_tex: None,
            engine_used: String::new(),
            rx: Some(rx),
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(ref rx) = self.rx {
            match rx.try_recv() {
                Ok(Ok((pdf_bytes, engine))) => {
                    match LoadedPdf::from_bytes(pdf_bytes) {
                        Ok(doc) => {
                            self.pdf = Some(doc);
                            self.engine_used = engine;
                            self.status = OfficePdfStatus::Ready;
                        }
                        Err(e) => {
                            self.status = OfficePdfStatus::Unavailable(format!("PDF load error: {}", e));
                        }
                    }
                    self.rx = None;
                    ctx.request_repaint();
                }
                Ok(Err(msg)) => {
                    self.status = OfficePdfStatus::Unavailable(msg);
                    self.rx = None;
                    ctx.request_repaint();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = OfficePdfStatus::Unavailable("Converter thread ended".into());
                    self.rx = None;
                }
            }
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.status, OfficePdfStatus::Ready) && self.pdf.is_some()
    }

    pub fn render_pdf_stage(
        &mut self,
        ui: &mut Ui,
        theme_cfg: &ThemeConfig,
        p: &Palette,
    ) {
        if let Some(ref mut doc) = self.pdf {
            // Keyboard Left/Right page navigation
            if ui.input(|i| i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::PageDown))
                && self.pdf_opts.current_page + 1 < doc.page_count
            {
                self.pdf_opts.current_page += 1;
                self.pdf_opts.page_dirty = true;
            }
            if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::PageUp))
                && self.pdf_opts.current_page > 0
            {
                self.pdf_opts.current_page -= 1;
                self.pdf_opts.page_dirty = true;
            }

            // Render PDF canvas across the full central stage; unified bottom bar is rendered by app.rs
            render_pdf_viewer(
                ui,
                doc,
                &mut self.pdf_opts,
                &mut self.pdf_tex,
                theme_cfg,
                false,
                p,
            );
        } else if matches!(self.status, OfficePdfStatus::Converting) {
            ui.centered_and_justified(|ui| {
                egui::Frame::NONE
                    .fill(p.bg_surface)
                    .stroke(Stroke::new(1.0_f32, p.border_subtle))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(24))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("RENDERING HIGH-FIDELITY DOCUMENT PAGES...")
                                    .monospace()
                                    .size(12.0)
                                    .strong()
                                    .color(p.accent),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Using Office/LibreOffice vector PDF pipeline for exact fonts, images & layout.")
                                    .size(11.5)
                                    .color(p.text_secondary),
                            );
                        });
                    });
            });
        }
    }
}

const MAX_CACHED_PDF_THUMB_BYTES: u64 = 64 * 1024 * 1024;

fn compute_cache_pdf_path(src: &Path) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(src.to_string_lossy().as_bytes());
    if let Ok(md) = std::fs::metadata(src) {
        hasher.update(md.len().to_le_bytes());
        if let Ok(mt) = md.modified() {
            if let Ok(dur) = mt.duration_since(std::time::UNIX_EPOCH) {
                hasher.update(dur.as_secs().to_le_bytes());
            }
        }
    }
    let hex: String = hasher
        .finalize()
        .iter()
        .take(12)
        .map(|b| format!("{:02x}", b))
        .collect();
    std::env::temp_dir()
        .join("ufo-neo-office-pdf")
        .join(format!("{}.pdf", hex))
}

fn cache_pdf_path(src: &Path) -> PathBuf {
    let path = compute_cache_pdf_path(src);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    path
}

/// Read an already-cached LibreOffice/Office PDF conversion for `src` without spawning any process
/// or creating directories. Returns `None` if no matching cache entry exists.
pub fn try_read_cached_office_pdf(src: &Path) -> Option<Vec<u8>> {
    let path = compute_cache_pdf_path(src);
    let md = std::fs::metadata(&path).ok()?;
    if !md.is_file() || md.len() == 0 || md.len() > MAX_CACHED_PDF_THUMB_BYTES {
        return None;
    }
    std::fs::read(&path).ok()
}

fn find_libreoffice() -> Option<PathBuf> {
    let candidates: &[&str] = &[
        "soffice",
        "libreoffice",
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        "/usr/bin/soffice",
        "/usr/bin/libreoffice",
    ];
    for c in candidates {
        let p = Path::new(c);
        if p.is_absolute() {
            if p.exists() {
                return Some(p.to_path_buf());
            }
        } else {
            let mut cmd = Command::new(c);
            cmd.arg("--version");
            hide_console_window(&mut cmd);
            if cmd.output().map(|o| o.status.success()).unwrap_or(false) {
                return Some(PathBuf::from(c));
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn hide_console_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
fn hide_console_window(_cmd: &mut Command) {}

fn convert_office_to_pdf_bytes(
    src: &Path,
    cat: OfficeDocCategory,
) -> Result<(Vec<u8>, String), String> {
    let cached = cache_pdf_path(src);
    if cached.exists() {
        if let Ok(bytes) = std::fs::read(&cached) {
            if bytes.starts_with(b"%PDF-") {
                return Ok((bytes, "CACHED PDF".into()));
            }
        }
    }

    // 1. Try LibreOffice headless first (fast, cross-platform, handles DOCX/PPTX/XLSX/ODT/ODP/ODS)
    if let Some(soffice) = find_libreoffice() {
        let work_dir = std::env::temp_dir().join(format!(
            "ufo-lo-{}",
            cached.file_stem().and_then(|s| s.to_str()).unwrap_or("job")
        ));
        let _ = std::fs::create_dir_all(&work_dir);
        let profile_dir = work_dir.join("profile");
        let profile_uri = format!(
            "file:///{}",
            profile_dir.to_string_lossy().replace('\\', "/")
        );
        let mut cmd = Command::new(&soffice);
        cmd.arg(format!("-env:UserInstallation={}", profile_uri))
            .arg("--headless")
            .arg("--nologo")
            .arg("--nofirststartwizard")
            .arg("--norestore")
            .arg("--convert-to")
            .arg("pdf")
            .arg("--outdir")
            .arg(&work_dir)
            .arg(src);
        hide_console_window(&mut cmd);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
                let produced = work_dir.join(format!("{}.pdf", stem));
                if let Ok(bytes) = std::fs::read(&produced) {
                    if bytes.starts_with(b"%PDF-") {
                        let _ = std::fs::write(&cached, &bytes);
                        let _ = std::fs::remove_dir_all(&work_dir);
                        return Ok((bytes, "LIBREOFFICE PDF".into()));
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&work_dir);
    }

    // 2. On Windows, try Microsoft Office COM automation via PowerShell (100% native Office fonts/charts/layouts!)
    #[cfg(target_os = "windows")]
    {
        if let Ok(bytes) = convert_via_ms_office_windows(src, &cached, cat) {
            return Ok((bytes, "MS OFFICE PDF".into()));
        }
    }
    let _ = cat;

    Err("Install LibreOffice or Microsoft Office for pixel-perfect PDF page rendering (showing Native View).".into())
}

#[cfg(target_os = "windows")]
fn convert_via_ms_office_windows(
    src: &Path,
    dst_pdf: &Path,
    cat: OfficeDocCategory,
) -> Result<Vec<u8>, String> {
    let abs_src = std::fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    let src_s = abs_src
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\'', "''");
    let dst_s = dst_pdf.to_string_lossy().replace('\'', "''");

    let ps_script = match cat {
        OfficeDocCategory::Word => format!(
            "$app = New-Object -ComObject Word.Application; $app.Visible = $false; \
             try {{ $doc = $app.Documents.Open('{src}', $false, $true); \
             $doc.ExportAsFixedFormat('{dst}', 17); $doc.Close($false) }} \
             finally {{ $app.Quit() }}",
            src = src_s,
            dst = dst_s
        ),
        OfficeDocCategory::PowerPoint => format!(
            "$app = New-Object -ComObject PowerPoint.Application; \
             try {{ $pres = $app.Presentations.Open('{src}', $true, $false, $false); \
             $pres.SaveAs('{dst}', 32); $pres.Close() }} \
             finally {{ $app.Quit() }}",
            src = src_s,
            dst = dst_s
        ),
        OfficeDocCategory::Excel => format!(
            "$app = New-Object -ComObject Excel.Application; $app.Visible = $false; $app.DisplayAlerts = $false; \
             try {{ $wb = $app.Workbooks.Open('{src}', 0, $true); \
             $wb.ExportAsFixedFormat(0, '{dst}'); $wb.Close($false) }} \
             finally {{ $app.Quit() }}",
            src = src_s,
            dst = dst_s
        ),
    };

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &ps_script]);
    hide_console_window(&mut cmd);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        let bytes = std::fs::read(dst_pdf).map_err(|e| e.to_string())?;
        if bytes.starts_with(b"%PDF-") {
            return Ok(bytes);
        }
    }
    Err("MS Office COM conversion unavailable".into())
}

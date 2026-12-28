#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
const LINUX_ICON_PNG: &[u8] = include_bytes!("../assets/Logo.png");

#[cfg(target_os = "windows")]
const THUMB_CLSID: &str = "{7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5501}";
#[cfg(target_os = "windows")]
const ITHUMBNAILPROVIDER_IID: &str = "{E357FCCD-A995-4576-B01F-234630154E96}";

/// Extensions that receive live UFO - Neo chamfered metadata preview thumbnails in Windows Explorer.
#[cfg(target_os = "windows")]
const THUMBNAIL_EXTS: &[&str] = &[
    ".glb", ".gltf", ".obj", ".stl", ".ply", ".fbx", ".3ds", ".dae", ".usd", ".usdz",
    ".step", ".stp", ".iges", ".igs", ".brep", ".dxf", ".splat", ".spz", ".ksplat",
    ".svg", ".exr", ".hdr", ".psd", ".avif", ".jxl", ".tga", ".dds", ".qoi",
    ".pdf", ".ttf", ".otf",
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".ico",
];

/// Common file extensions registered for OS "Open With" integration.
#[allow(dead_code)]
const OPEN_WITH_EXTS: &[&str] = &[
    ".txt", ".md", ".markdown", ".mdx", ".json", ".yaml", ".yml", ".toml", ".xml", ".csv", ".tsv",
    ".html", ".htm", ".css", ".js", ".ts", ".rs", ".py", ".c", ".cpp", ".h", ".java", ".go", ".sh",
    ".ps1", ".log", ".ini", ".cfg", ".conf", ".rtf", ".tex", ".rst", ".org", ".adoc",
    ".pdf", ".docx", ".xlsx", ".pptx", ".odt", ".ods", ".odp", ".epub",
    ".mp3", ".wav", ".flac", ".ogg", ".opus", ".m4a", ".aac", ".wma", ".aiff",
    ".mp4", ".mkv", ".webm", ".mov", ".avi", ".wmv", ".flv", ".m4v", ".mpeg",
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".tif", ".tiff", ".ico", ".icns", ".tga",
    ".avif", ".jxl", ".jp2", ".psd", ".ora", ".kra", ".exr", ".hdr", ".dds", ".qoi",
    ".svg", ".svgz", ".ai", ".eps", ".ps", ".fig", ".sketch", ".emf", ".wmf",
    ".glb", ".gltf", ".obj", ".stl", ".ply", ".fbx", ".3ds", ".dae", ".bvh", ".usd", ".usdz",
    ".step", ".stp", ".iges", ".igs", ".brep", ".dxf", ".dwg",
    ".splat", ".spz", ".ksplat", ".zip", ".7z", ".rar", ".tar", ".gz", ".ttf", ".otf", ".woff2",
];

/// Check whether optional OS thumbnail hooks are currently enabled for this user.
/// Always false by default until the user explicitly opts in via the warning dialog.
pub fn is_os_thumbnails_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        let clsid_key = format!(r"HKCU\Software\Classes\CLSID\{}", THUMB_CLSID);
        let app_sh = format!(
            r"HKCU\Software\Classes\Applications\ufo-neo.exe\ShellEx\{}",
            ITHUMBNAILPROVIDER_IID
        );
        return reg_key_exists(&clsid_key) && reg_key_exists(&app_sh);
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local/share/thumbnailers/ufo-neo.thumbnailer")
                .is_file();
        }
        return false;
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        false
    }
}

/// Opt-in: register isolated OS thumbnail hooks for files associated with UFO Neo.
/// Never called automatically by the installer or Open With registration.
pub fn enable_os_thumbnails() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot resolve exe path: {}", e))?;

    #[cfg(target_os = "windows")]
    {
        let Some(parent) = exe.parent() else {
            return Err("Cannot resolve executable directory".into());
        };
        let dll_path = parent.join("ufo_neo_thumb.dll");
        if !dll_path.is_file() {
            return Err("ufo_neo_thumb.dll not found next to ufo-neo.exe".into());
        }

        // Ensure base Open With entries exist so Applications\ufo-neo.exe resolves cleanly.
        let _ = register_open_with_exe(&exe);

        let dll_str = dll_path.display().to_string();
        let clsid_key = format!(r"HKCU\Software\Classes\CLSID\{}", THUMB_CLSID);
        let inproc_key = format!(r"{}\InprocServer32", clsid_key);
        run_reg(&["add", &clsid_key, "/ve", "/t", "REG_SZ", "/d", "UFO - Neo Thumbnail Provider", "/f"])?;
        // Ensure process isolation stays enabled (never inject into explorer.exe)
        let _ = run_reg(&["delete", &clsid_key, "/v", "DisableProcessIsolation", "/f"]);
        run_reg(&["add", &inproc_key, "/ve", "/t", "REG_SZ", "/d", &dll_str, "/f"])?;
        run_reg(&["add", &inproc_key, "/v", "ThreadingModel", "/t", "REG_SZ", "/d", "Apartment", "/f"])?;

        let app_sh = format!(r"HKCU\Software\Classes\Applications\ufo-neo.exe\ShellEx\{}", ITHUMBNAILPROVIDER_IID);
        let prog_sh = format!(r"HKCU\Software\Classes\UFONeo.File\ShellEx\{}", ITHUMBNAILPROVIDER_IID);
        run_reg(&["add", &app_sh, "/ve", "/t", "REG_SZ", "/d", THUMB_CLSID, "/f"])?;
        run_reg(&["add", &prog_sh, "/ve", "/t", "REG_SZ", "/d", THUMB_CLSID, "/f"])?;

        for ext in THUMBNAIL_EXTS {
            delete_hkcu_ext_thumb_if_owned(ext);
        }
        refresh_windows_shell_icons();
        return Ok("EXPLORER THUMBNAILS ENABLED (ISOLATED DLLHOST)".into());
    }

    #[cfg(target_os = "linux")]
    {
        let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let thumb_dir = PathBuf::from(&home).join(".local/share/thumbnailers");
        let _ = std::fs::create_dir_all(&thumb_dir);
        let thumb_content = format!(
            "[Thumbnailer Entry]\n\
             TryExec={exe}\n\
             Exec=\"{exe}\" --thumbnail %i %o %s\n\
             MimeType=model/gltf-binary;model/gltf+json;model/obj;model/stl;model/step;application/step;model/iges;model/vrml;model/x3d+xml;image/png;image/jpeg;image/webp;image/gif;image/svg+xml;image/avif;image/jxl;image/tiff;image/x-exr;image/vnd.radiance;image/vnd.adobe.photoshop;application/pdf;application/vnd.openxmlformats-officedocument.wordprocessingml.document;application/vnd.openxmlformats-officedocument.presentationml.presentation;application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;application/vnd.oasis.opendocument.text;application/vnd.oasis.opendocument.presentation;application/vnd.oasis.opendocument.spreadsheet;text/csv;text/tab-separated-values;font/ttf;font/otf;application/zip;application/x-7z-compressed;text/plain;text/markdown;\n",
            exe = exe.display()
        );
        std::fs::write(thumb_dir.join("ufo-neo.thumbnailer"), thumb_content)
            .map_err(|e| format!("Failed to write .thumbnailer file: {}", e))?;
        let fail_cache = PathBuf::from(&home).join(".cache/thumbnails/fail");
        if fail_cache.is_dir() {
            let _ = std::fs::remove_dir_all(&fail_cache);
        }
        return Ok("LINUX THUMBNAILER ENABLED".into());
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("OS thumbnail hooks are only available on Windows and Linux".into())
    }
}

/// Remove optional OS thumbnail hooks without touching Open With associations.
pub fn disable_os_thumbnails() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        let clsid_key = format!(r"HKCU\Software\Classes\CLSID\{}", THUMB_CLSID);
        let app_sh = format!(r"HKCU\Software\Classes\Applications\ufo-neo.exe\ShellEx\{}", ITHUMBNAILPROVIDER_IID);
        let prog_sh = format!(r"HKCU\Software\Classes\UFONeo.File\ShellEx\{}", ITHUMBNAILPROVIDER_IID);
        let _ = run_reg(&["delete", &app_sh, "/f"]);
        let _ = run_reg(&["delete", &prog_sh, "/f"]);
        let _ = run_reg(&["delete", &clsid_key, "/f"]);
        for ext in THUMBNAIL_EXTS {
            delete_hkcu_ext_thumb_if_owned(ext);
        }
        refresh_windows_shell_icons();
        return Ok("OS THUMBNAILS OFF // CLEAR THUMBNAIL CACHE IF OLD PREVIEWS REMAIN".into());
    }

    #[cfg(target_os = "linux")]
    {
        let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let thumb_entry = PathBuf::from(&home).join(".local/share/thumbnailers/ufo-neo.thumbnailer");
        if thumb_entry.exists() {
            let _ = std::fs::remove_file(&thumb_entry);
        }
        return Ok("LINUX THUMBNAILER OFF // CLEAR ~/.cache/thumbnails IF OLD PREVIEWS REMAIN".into());
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Ok("OS THUMBNAILS OFF".into())
    }
}

/// Register UFO-Neo in the OS "Open With" menu ONLY (zero OS thumbnail hooks).
/// Requires NO administrator/root privileges.
pub fn register_open_with() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot resolve exe path: {}", e))?;
    register_open_with_exe(&exe)
}

/// Remove UFO-Neo from the OS "Open With" menu (and disable any optional OS thumbnail hooks).
pub fn unregister_open_with() -> Result<String, String> {
    let _ = disable_os_thumbnails();

    #[cfg(target_os = "windows")]
    {
        run_reg(&["delete", r"HKCU\Software\Classes\Applications\ufo-neo.exe", "/f"])?;
        let _ = run_reg(&["delete", r"HKCU\Software\Classes\*\OpenWithList\ufo-neo.exe", "/f"]);
        let _ = run_reg(&["delete", r"HKCU\Software\Classes\*\shell\OpenWithUFONeo", "/f"]);
        let _ = run_reg(&["delete", r"HKCU\Software\Classes\UFONeo.File", "/f"]);
        let _ = run_reg(&[
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\ufo-neo.exe",
            "/f",
        ]);
        refresh_windows_shell_icons();
        Ok("REMOVED FROM WINDOWS OPEN WITH".into())
    }

    #[cfg(target_os = "linux")]
    {
        let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let desktop = PathBuf::from(&home).join(".local/share/applications/ufo-neo.desktop");
        if desktop.exists() {
            let _ = std::fs::remove_file(&desktop);
        }
        let icon = PathBuf::from(&home).join(".local/share/icons/hicolor/256x256/apps/ufo-neo.png");
        if icon.exists() {
            let _ = std::fs::remove_file(&icon);
        }
        let _ = std::process::Command::new("update-desktop-database")
            .arg(PathBuf::from(&home).join(".local/share/applications"))
            .status();
        Ok("REMOVED FROM LINUX OPEN WITH".into())
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Ok("UNREGISTERED (USE FINDER OPEN WITH ON MACOS)".into())
    }
}

#[cfg(target_os = "windows")]
fn reg_key_exists(key: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg.exe")
        .args(["query", key])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn run_reg(args: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let status = std::process::Command::new("reg.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Failed to invoke reg.exe: {}", e))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("reg.exe exited with {:?}", status.code()))
    }
}

#[cfg(target_os = "windows")]
fn delete_hkcu_ext_thumb_if_owned(ext: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let ext_sh = format!(r"HKCU\Software\Classes\{}\ShellEx\{}", ext, ITHUMBNAILPROVIDER_IID);
    let Ok(out) = std::process::Command::new("reg.exe")
        .args(["query", &ext_sh, "/ve"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    if stdout.to_ascii_lowercase().contains(&THUMB_CLSID.to_ascii_lowercase()) {
        let _ = run_reg(&["delete", &ext_sh, "/f"]);
    }
}

#[cfg(target_os = "windows")]
fn refresh_windows_shell_icons() {
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    const SHCNF_IDLIST: u32 = 0x0000;

    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(
            w_event_id: i32,
            u_flags: u32,
            dw_item1: *const std::ffi::c_void,
            dw_item2: *const std::ffi::c_void,
        );
    }

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}

#[allow(unused_variables)]
fn register_open_with_exe(exe: &std::path::Path) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        let exe_str = exe.display().to_string();
        let cmd_str = format!("\"{}\" \"%1\"", exe_str);
        let icon_str = format!("\"{}\",0", exe_str);

        // 1. Applications\ufo-neo.exe (standard Windows "Open With" dialog entry + icon)
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\Applications\ufo-neo.exe",
            "/v",
            "FriendlyAppName",
            "/t",
            "REG_SZ",
            "/d",
            "Universal File Opener (UFO) - Neo",
            "/f",
        ])?;
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\Applications\ufo-neo.exe\DefaultIcon",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &icon_str,
            "/f",
        ])?;
        let _ = run_reg(&[
            "add",
            r"HKCU\Software\Classes\Applications\ufo-neo.exe\shell\open",
            "/v",
            "FriendlyAppName",
            "/t",
            "REG_SZ",
            "/d",
            "Universal File Opener (UFO) - Neo",
            "/f",
        ]);
        let _ = run_reg(&[
            "add",
            r"HKCU\Software\Classes\Applications\ufo-neo.exe\shell\open",
            "/v",
            "Icon",
            "/t",
            "REG_SZ",
            "/d",
            &icon_str,
            "/f",
        ]);
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\Applications\ufo-neo.exe\shell\open\command",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &cmd_str,
            "/f",
        ])?;

        // 2. App Paths registration (helps Windows Shell resolve exe icon & path)
        let _ = run_reg(&[
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\ufo-neo.exe",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &exe_str,
            "/f",
        ]);
        if let Some(parent) = exe.parent() {
            let _ = run_reg(&[
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\ufo-neo.exe",
                "/v",
                "Path",
                "/t",
                "REG_SZ",
                "/d",
                &parent.display().to_string(),
                "/f",
            ]);
        }

        // 3. ProgID + DefaultIcon + Universal "*" OpenWithList & Right-click "Open with UFO - Neo"
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\UFONeo.File",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            "Universal File Opener (UFO) - Neo",
            "/f",
        ])?;
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\UFONeo.File\DefaultIcon",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &icon_str,
            "/f",
        ])?;
        run_reg(&[
            "add",
            r"HKCU\Software\Classes\UFONeo.File\shell\open\command",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &cmd_str,
            "/f",
        ])?;
        let _ = run_reg(&[
            "add",
            r"HKCU\Software\Classes\*\OpenWithList\ufo-neo.exe",
            "/f",
        ]);
        let _ = run_reg(&[
            "add",
            r"HKCU\Software\Classes\*\shell\OpenWithUFONeo",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            "Open with UFO - Neo",
            "/f",
        ]);
        let _ = run_reg(&[
            "add",
            r"HKCU\Software\Classes\*\shell\OpenWithUFONeo",
            "/v",
            "Icon",
            "/t",
            "REG_SZ",
            "/d",
            &icon_str,
            "/f",
        ]);
        let _ = run_reg(&[
            "add",
            r"HKCU\Software\Classes\*\shell\OpenWithUFONeo\command",
            "/ve",
            "/t",
            "REG_SZ",
            "/d",
            &cmd_str,
            "/f",
        ]);

        // 4. SupportedTypes under Applications\ufo-neo.exe
        for ext in OPEN_WITH_EXTS {
            let _ = run_reg(&[
                "add",
                r"HKCU\Software\Classes\Applications\ufo-neo.exe\SupportedTypes",
                "/v",
                ext,
                "/t",
                "REG_SZ",
                "/d",
                "",
                "/f",
            ]);
        }

        // OS thumbnail hooks are strictly OFF by default — Open With only.
        refresh_windows_shell_icons();
        return Ok("REGISTERED IN WINDOWS OPEN WITH (OS THUMBNAILS UNTOUCHED)".into());
    }

    #[cfg(target_os = "linux")]
    {
        let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let apps_dir = PathBuf::from(&home).join(".local/share/applications");
        let _ = std::fs::create_dir_all(&apps_dir);
        let icons_dir = PathBuf::from(&home).join(".local/share/icons/hicolor/256x256/apps");
        let _ = std::fs::create_dir_all(&icons_dir);
        let _ = std::fs::write(icons_dir.join("ufo-neo.png"), LINUX_ICON_PNG);

        let desktop_path = apps_dir.join("ufo-neo.desktop");
        let desktop_content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Universal File Opener (UFO) - Neo\n\
             GenericName=Universal File Viewer\n\
             Comment=Fast native WGPU universal file viewer for text, images, PDFs, vectors & 3D models\n\
             Exec=\"{}\" %F\n\
             Icon=ufo-neo\n\
             Terminal=false\n\
             Categories=Utility;Viewer;Graphics;Development;\n\
             MimeType=text/plain;text/markdown;text/html;application/json;application/xml;application/pdf;audio/mpeg;audio/flac;audio/wav;audio/ogg;audio/mp4;audio/aac;video/mp4;video/x-matroska;video/webm;video/quicktime;video/x-msvideo;image/png;image/jpeg;image/webp;image/gif;image/svg+xml;image/avif;image/tiff;image/x-exr;model/gltf-binary;model/gltf+json;model/obj;model/stl;application/octet-stream;\n\
             StartupWMClass=UFO-Neo\n",
            exe.display()
        );
        std::fs::write(&desktop_path, desktop_content)
            .map_err(|e| format!("Failed to write .desktop file: {}", e))?;

        let _ = std::process::Command::new("update-desktop-database")
            .arg(&apps_dir)
            .status();

        return Ok("REGISTERED IN LINUX OPEN WITH (OS THUMBNAILS UNTOUCHED)".into());
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Open With registration is built for Windows and Linux".into())
    }
}

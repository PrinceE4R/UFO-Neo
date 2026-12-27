#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
const LINUX_ICON_PNG: &[u8] = include_bytes!("../assets/Logo.png");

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

/// Register UFO-Neo in the OS "Open With" menu (Windows HKCU Registry / Linux .desktop).
/// Requires NO administrator/root privileges.
pub fn register_open_with() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot resolve exe path: {}", e))?;
    register_open_with_exe(&exe)
}

/// Remove UFO-Neo from the OS "Open With" menu.
pub fn unregister_open_with() -> Result<String, String> {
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
fn refresh_windows_shell_icons() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let _ = std::process::Command::new("ie4uinit.exe")
        .arg("-show")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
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

        refresh_windows_shell_icons();
        return Ok("REGISTERED IN WINDOWS EXPLORER OPEN WITH".into());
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

        return Ok("REGISTERED IN LINUX OPEN WITH (.DESKTOP)".into());
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Open With registration is built for Windows and Linux".into())
    }
}

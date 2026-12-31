#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
const LINUX_ICON_PNG: &[u8] = include_bytes!("../assets/Logo.png");

#[cfg(target_os = "windows")]
const LEGACY_THUMB_CLSID: &str = "{7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5501}";
#[cfg(target_os = "windows")]
const ITHUMBNAILPROVIDER_IID: &str = "{E357FCCD-A995-4576-B01F-234630154E96}";

/// Separate, isolated Windows Explorer COM thumbnail provider DLLs.
/// Each DLL runs in its own Windows `dllhost.exe` surrogate (never inside `explorer.exe`).
/// Standard OS-native formats (.png, .jpg, .webp, .gif, .bmp, .ico, .tif, .mp4, .mov, .wmv, .avi, .exe, .dll)
/// are intentionally omitted so Windows always falls back to its own native thumbnailer.
#[cfg(target_os = "windows")]
struct ThumbModuleSpec {
    dll_name: &'static str,
    clsid: &'static str,
    label: &'static str,
    exts: &'static [&'static str],
}

#[cfg(target_os = "windows")]
const THUMB_MODULES: &[ThumbModuleSpec] = &[
    ThumbModuleSpec {
        dll_name: "ufo_thumb_3d.dll",
        clsid: "{7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5511}",
        label: "UFO - Neo 3D & CAD Thumbnail Provider",
        exts: &[
            ".glb", ".gltf", ".obj", ".stl", ".3mf", ".ply", ".fbx", ".3ds", ".dae",
            ".off", ".vrm", ".usd", ".usdz", ".step", ".stp", ".p21", ".iges", ".igs",
            ".brep", ".dxf", ".dwg", ".splat", ".spz", ".ksplat",
        ],
    },
    ThumbModuleSpec {
        dll_name: "ufo_thumb_media.dll",
        clsid: "{7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5512}",
        label: "UFO - Neo Media & Vector Thumbnail Provider",
        exts: &[
            ".svg", ".svgz", ".eps", ".ai",
            ".exr", ".hdr", ".psd", ".ora", ".kra", ".tga", ".dds", ".qoi",
            ".mkv", ".webm", ".flv",
            ".mp3", ".flac", ".wav", ".ogg", ".opus", ".m4a", ".aac", ".wma", ".aiff",
        ],
    },
    ThumbModuleSpec {
        dll_name: "ufo_thumb_docs.dll",
        clsid: "{7F4B2C91-5E8A-4D31-9B6F-8E2D1A4C5513}",
        label: "UFO - Neo Documents, Fonts & Archives Thumbnail Provider",
        exts: &[
            ".pdf", ".epub",
            ".docx", ".docm", ".dotx", ".dotm", ".odt", ".fodt",
            ".pptx", ".pptm", ".ppsx", ".potx", ".odp", ".otp", ".key",
            ".xlsx", ".xlsm", ".xltx", ".xltm", ".ods", ".ots", ".fods", ".csv", ".tsv",
            ".txt", ".md", ".markdown", ".mdx", ".rst", ".tex", ".rtf", ".org", ".adoc",
            ".rs", ".py", ".js", ".ts", ".tsx", ".jsx", ".c", ".cpp", ".h", ".hpp",
            ".java", ".go", ".cs", ".sh", ".ps1", ".sql",
            ".json", ".yaml", ".yml", ".toml", ".xml", ".ini", ".cfg", ".conf", ".log",
            ".html", ".htm", ".css", ".scss",
            ".ttf", ".otf", ".woff", ".woff2",
            ".zip", ".7z", ".rar", ".tar", ".gz", ".xz", ".zst",
        ],
    },
];

/// Legacy OS-native extensions that older builds may have hooked; always cleaned on enable/disable.
#[cfg(target_os = "windows")]
const OS_NATIVE_EXTS_TO_CLEAN: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".jpe", ".jfif", ".webp", ".gif", ".bmp", ".dib",
    ".ico", ".tif", ".tiff", ".mp4", ".m4v", ".mov", ".wmv", ".avi", ".exe", ".dll",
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
/// Always false by default until the user explicitly opts in via the caution dialog.
pub fn is_os_thumbnails_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        for m in THUMB_MODULES {
            let clsid_key = format!(r"HKCU\Software\Classes\CLSID\{}", m.clsid);
            if reg_key_exists(&clsid_key) {
                return true;
            }
        }
        let legacy_key = format!(r"HKCU\Software\Classes\CLSID\{}", LEGACY_THUMB_CLSID);
        return reg_key_exists(&legacy_key);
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

/// Opt-in: register isolated per-category OS thumbnail hooks ONLY for formats the OS does not
/// natively thumbnail. Never called automatically by the installer or Open With registration.
pub fn enable_os_thumbnails() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot resolve exe path: {}", e))?;

    #[cfg(target_os = "windows")]
    {
        let Some(parent) = exe.parent() else {
            return Err("Cannot resolve executable directory".into());
        };

        // Remove any legacy single-DLL / catch-all hooks so OS-native formats stay on Windows default.
        cleanup_legacy_windows_hooks();

        let mut registered = Vec::new();
        for m in THUMB_MODULES {
            let dll_path = parent.join(m.dll_name);
            if !dll_path.is_file() {
                continue;
            }
            let dll_str = dll_path.display().to_string();
            let clsid_key = format!(r"HKCU\Software\Classes\CLSID\{}", m.clsid);
            let inproc_key = format!(r"{}\InprocServer32", clsid_key);
            run_reg(&["add", &clsid_key, "/ve", "/t", "REG_SZ", "/d", m.label, "/f"])?;
            // Keep process isolation strictly enabled (runs in dllhost.exe, never in explorer.exe)
            let _ = run_reg(&["delete", &clsid_key, "/v", "DisableProcessIsolation", "/f"]);
            run_reg(&["add", &inproc_key, "/ve", "/t", "REG_SZ", "/d", &dll_str, "/f"])?;
            run_reg(&["add", &inproc_key, "/v", "ThreadingModel", "/t", "REG_SZ", "/d", "Apartment", "/f"])?;

            for ext in m.exts {
                let ext_sh = format!(r"HKCU\Software\Classes\{}\ShellEx\{}", ext, ITHUMBNAILPROVIDER_IID);
                let _ = run_reg(&["add", &ext_sh, "/ve", "/t", "REG_SZ", "/d", m.clsid, "/f"]);
            }
            registered.push(m.dll_name);
        }

        if registered.is_empty() {
            return Err(
                "Thumbnail DLLs (ufo_thumb_3d/media/docs.dll) not found next to ufo-neo.exe — use the MSI installer or ZIP package for Explorer thumbnails"
                    .into(),
            );
        }

        refresh_windows_shell_icons();
        return Ok(format!(
            "EXPLORER THUMBNAILS ENABLED ({} ISOLATED MODULES)",
            registered.len()
        ));
    }

    #[cfg(target_os = "linux")]
    {
        let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let thumb_dir = PathBuf::from(&home).join(".local/share/thumbnailers");
        let _ = std::fs::create_dir_all(&thumb_dir);
        // Only register formats Linux file managers do not natively thumbnail;
        // standard raster images (png/jpg/webp/gif/bmp/tiff) and mp4/mov/avi stay on OS defaults.
        let thumb_content = format!(
            "[Thumbnailer Entry]\n\
             TryExec={exe}\n\
             Exec=\"{exe}\" --thumbnail %i %o %s\n\
             MimeType=model/gltf-binary;model/gltf+json;model/obj;model/stl;model/step;application/step;model/iges;model/vrml;model/x3d+xml;image/svg+xml;image/avif;image/jxl;image/x-exr;image/vnd.radiance;image/vnd.adobe.photoshop;image/x-tga;image/qoi;application/vnd.openxmlformats-officedocument.wordprocessingml.document;application/vnd.openxmlformats-officedocument.presentationml.presentation;application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;application/vnd.oasis.opendocument.text;application/vnd.oasis.opendocument.presentation;application/vnd.oasis.opendocument.spreadsheet;text/csv;text/tab-separated-values;text/markdown;text/plain;font/ttf;font/otf;font/woff2;audio/mpeg;audio/flac;audio/wav;audio/ogg;audio/opus;audio/mp4;video/x-matroska;video/webm;video/x-flv;application/zip;application/x-7z-compressed;application/x-tar;\n",
            exe = exe.display()
        );
        std::fs::write(thumb_dir.join("ufo-neo.thumbnailer"), thumb_content)
            .map_err(|e| format!("Failed to write .thumbnailer file: {}", e))?;
        let fail_cache = PathBuf::from(&home).join(".cache/thumbnails/fail");
        if fail_cache.is_dir() {
            let _ = std::fs::remove_dir_all(&fail_cache);
        }
        return Ok("LINUX THUMBNAILER ENABLED (NON-NATIVE FORMATS)".into());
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
        cleanup_legacy_windows_hooks();
        for m in THUMB_MODULES {
            let clsid_key = format!(r"HKCU\Software\Classes\CLSID\{}", m.clsid);
            let _ = run_reg(&["delete", &clsid_key, "/f"]);
            for ext in m.exts {
                delete_hkcu_ext_thumb_if_owned(ext);
            }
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

#[cfg(target_os = "windows")]
fn cleanup_legacy_windows_hooks() {
    let legacy_clsid_key = format!(r"HKCU\Software\Classes\CLSID\{}", LEGACY_THUMB_CLSID);
    let app_sh = format!(r"HKCU\Software\Classes\Applications\ufo-neo.exe\ShellEx\{}", ITHUMBNAILPROVIDER_IID);
    let prog_sh = format!(r"HKCU\Software\Classes\UFONeo.File\ShellEx\{}", ITHUMBNAILPROVIDER_IID);
    let _ = run_reg(&["delete", &app_sh, "/f"]);
    let _ = run_reg(&["delete", &prog_sh, "/f"]);
    let _ = run_reg(&["delete", &legacy_clsid_key, "/f"]);
    for ext in OS_NATIVE_EXTS_TO_CLEAN {
        delete_hkcu_ext_thumb_if_owned(ext);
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
    let stdout = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    let owned = stdout.contains(&LEGACY_THUMB_CLSID.to_ascii_lowercase())
        || THUMB_MODULES
            .iter()
            .any(|m| stdout.contains(&m.clsid.to_ascii_lowercase()));
    if owned {
        let _ = run_reg(&["delete", &ext_sh, "/f"]);
    }
}

/// Force the OS file manager to re-extract and refresh the cached thumbnail for a single file.
/// Safe and targeted: uses documented `IThumbnailCache::GetThumbnail(..., WTS_FORCEEXTRACTION)` +
/// `SHChangeNotify(SHCNE_UPDATEITEM)` on Windows (zero registry changes, zero Explorer restarts).
pub fn refresh_os_thumbnail_for_path(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Guid {
            data1: u32,
            data2: u16,
            data3: u16,
            data4: [u8; 8],
        }

        const CLSID_LOCAL_THUMBNAIL_CACHE: Guid = Guid {
            data1: 0x50EF_4544,
            data2: 0xAC9F,
            data3: 0x4A8E,
            data4: [0xB2, 0x1B, 0x8A, 0x26, 0x18, 0x0D, 0xB1, 0x3F],
        };
        const IID_ITHUMBNAIL_CACHE: Guid = Guid {
            data1: 0xF676_C15D,
            data2: 0x596A,
            data3: 0x4CE2,
            data4: [0x82, 0x34, 0x33, 0x99, 0x6F, 0x44, 0x5D, 0xB1],
        };
        const IID_ISHELL_ITEM: Guid = Guid {
            data1: 0x4382_6D1E,
            data2: 0xE718,
            data3: 0x42EE,
            data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
        };
        const CLSCTX_INPROC_SERVER: u32 = 1;
        const COINIT_APARTMENTTHREADED: u32 = 0x2;
        const WTS_FORCEEXTRACTION: u32 = 0x4;
        const SHCNE_UPDATEITEM: i32 = 0x0000_2000;
        const SHCNF_PATHW: u32 = 0x0005;
        const SHCNF_FLUSHNOWAIT: u32 = 0x2000;

        #[repr(C)]
        struct IUnknownVtbl {
            query_interface: usize,
            add_ref: usize,
            release: unsafe extern "system" fn(this: *mut c_void) -> u32,
        }
        #[repr(C)]
        struct IThumbnailCacheVtbl {
            query_interface: usize,
            add_ref: usize,
            release: unsafe extern "system" fn(this: *mut c_void) -> u32,
            get_thumbnail: unsafe extern "system" fn(
                this: *mut c_void,
                psi: *mut c_void,
                cxy_requested_thumb_size: u32,
                flags: u32,
                ppv_thumb: *mut *mut c_void,
                p_out_flags: *mut u32,
                p_thumbnail_id: *mut [u8; 16],
            ) -> i32,
        }

        #[link(name = "ole32")]
        extern "system" {
            fn CoInitializeEx(reserved: *mut c_void, dw_co_init: u32) -> i32;
            fn CoUninitialize();
            fn CoCreateInstance(
                rclsid: *const Guid,
                p_unk_outer: *mut c_void,
                dw_cls_context: u32,
                riid: *const Guid,
                ppv: *mut *mut c_void,
            ) -> i32;
        }
        #[link(name = "shell32")]
        extern "system" {
            fn SHCreateItemFromParsingName(
                psz_path: *const u16,
                pbc: *mut c_void,
                riid: *const Guid,
                ppv: *mut *mut c_void,
            ) -> i32;
            fn SHChangeNotify(
                w_event_id: i32,
                u_flags: u32,
                dw_item1: *const c_void,
                dw_item2: *const c_void,
            );
        }

        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let co_hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
            let should_uninit = co_hr == 0 || co_hr == 1;

            let mut psi: *mut c_void = std::ptr::null_mut();
            let mut cache: *mut c_void = std::ptr::null_mut();
            if SHCreateItemFromParsingName(
                wide.as_ptr(),
                std::ptr::null_mut(),
                &IID_ISHELL_ITEM,
                &mut psi,
            ) >= 0
                && !psi.is_null()
            {
                if CoCreateInstance(
                    &CLSID_LOCAL_THUMBNAIL_CACHE,
                    std::ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_ITHUMBNAIL_CACHE,
                    &mut cache,
                ) >= 0
                    && !cache.is_null()
                {
                    let vtbl = *(cache as *const *const IThumbnailCacheVtbl);
                    // Force re-extraction across all standard Explorer icon buckets (small/medium/large/extra-large/jumbo).
                    for sz in [48u32, 96, 256, 768, 1280] {
                        let mut thumb: *mut c_void = std::ptr::null_mut();
                        let mut out_flags: u32 = 0;
                        let mut thumb_id = [0u8; 16];
                        let _ = ((*vtbl).get_thumbnail)(
                            cache,
                            psi,
                            sz,
                            WTS_FORCEEXTRACTION,
                            &mut thumb,
                            &mut out_flags,
                            &mut thumb_id,
                        );
                        if !thumb.is_null() {
                            let tvtbl = *(thumb as *const *const IUnknownVtbl);
                            let _ = ((*tvtbl).release)(thumb);
                        }
                    }
                    let _ = ((*vtbl).release)(cache);
                }
                let pvtbl = *(psi as *const *const IUnknownVtbl);
                let _ = ((*pvtbl).release)(psi);
            }

            SHChangeNotify(
                SHCNE_UPDATEITEM,
                SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
                wide.as_ptr() as *const c_void,
                std::ptr::null(),
            );

            if should_uninit {
                CoUninitialize();
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let _ = path;
        if let Ok(home) = std::env::var("HOME") {
            let fail_cache = PathBuf::from(home).join(".cache/thumbnails/fail");
            if fail_cache.is_dir() {
                let _ = std::fs::remove_dir_all(&fail_cache);
            }
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = path;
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

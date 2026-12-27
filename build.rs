fn main() {
    println!("cargo:rustc-check-cfg=cfg(ufo_has_occt)");
    println!("cargo:rerun-if-changed=assets/Logo.png");
    println!("cargo:rerun-if-changed=assets/Logo.ico");
    println!("cargo:rerun-if-changed=native/occt_bridge.cpp");
    println!("cargo:rerun-if-env-changed=OCCT_INCLUDE_DIR");
    println!("cargo:rerun-if-env-changed=OCCT_LIB_DIR");
    println!("cargo:rerun-if-env-changed=UFO_DISABLE_OCCT");

    #[cfg(target_os = "windows")]
    embed_windows_icon();

    try_build_occt_bridge();
}

fn try_build_occt_bridge() {
    use std::path::{Path, PathBuf};

    if matches!(
        std::env::var("UFO_DISABLE_OCCT")
            .ok()
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("1" | "true" | "yes")
    ) {
        println!("cargo:warning=UFO_DISABLE_OCCT enabled; building standalone binary without native OCCT DLLs");
        return;
    }

    if !Path::new("native/occt_bridge.cpp").exists() {
        return;
    }

    let env_inc = std::env::var("OCCT_INCLUDE_DIR").ok().map(PathBuf::from);
    let env_lib = std::env::var("OCCT_LIB_DIR").ok().map(PathBuf::from);

    let candidate_includes: Vec<PathBuf> = [
        env_inc.clone(),
        Some(PathBuf::from("/usr/include/opencascade")),
        Some(PathBuf::from("/usr/local/include/opencascade")),
        Some(PathBuf::from("/opt/homebrew/include/opencascade")),
        Some(PathBuf::from(r"C:\OpenCASCADE\inc")),
    ]
    .into_iter()
    .flatten()
    .collect();

    let inc_dir = candidate_includes
        .into_iter()
        .find(|d| d.join("BRepMesh_IncrementalMesh.hxx").is_file());

    let Some(inc_dir) = inc_dir else {
        if std::env::var("CARGO_FEATURE_OCCT").is_ok() {
            println!("cargo:warning=Feature 'occt' enabled but OpenCASCADE headers (BRepMesh_IncrementalMesh.hxx) were not found. Set OCCT_INCLUDE_DIR and OCCT_LIB_DIR.");
        }
        return;
    };

    let candidate_libs: Vec<PathBuf> = [
        env_lib,
        Some(PathBuf::from("/usr/lib/x86_64-linux-gnu")),
        Some(PathBuf::from("/usr/lib/aarch64-linux-gnu")),
        Some(PathBuf::from("/usr/lib")),
        Some(PathBuf::from("/usr/local/lib")),
        Some(PathBuf::from("/opt/homebrew/lib")),
        Some(PathBuf::from(r"C:\OpenCASCADE\win64\vc14\lib")),
    ]
    .into_iter()
    .flatten()
    .collect();

    let lib_dir = candidate_libs.into_iter().find(|d| {
        d.join("libTKMesh.so").exists()
            || d.join("libTKMesh.dylib").exists()
            || d.join("TKMesh.lib").exists()
    });

    let Some(lib_dir) = lib_dir else {
        return;
    };

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .file("native/occt_bridge.cpp")
        .include(&inc_dir)
        .warnings(false);

    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        build.flag("/std:c++17").flag("/EHsc");
    } else {
        build.flag("-std=c++17");
    }

    build.compile("ufo_occt_bridge");

    println!("cargo:rustc-link-search=native={}", lib_dir.display());

    // OCCT 7.8+ renamed TKSTEP/TKIGES -> TKDESTEP/TKDEIGES; detect whichever exists in lib_dir
    let has_lib = |name: &str| -> bool {
        lib_dir.join(format!("lib{}.so", name)).exists()
            || lib_dir.join(format!("lib{}.dylib", name)).exists()
            || lib_dir.join(format!("{}.lib", name)).exists()
    };

    let step_lib = if has_lib("TKDESTEP") { "TKDESTEP" } else { "TKSTEP" };
    let iges_lib = if has_lib("TKDEIGES") { "TKDEIGES" } else { "TKIGES" };

    for lib in [
        step_lib,
        iges_lib,
        "TKDE",
        "TKXSBase",
        "TKSTEPBase",
        "TKSTEPAttr",
        "TKMesh",
        "TKShHealing",
        "TKGeomAlgo",
        "TKBRep",
        "TKTopAlgo",
        "TKG3d",
        "TKG2d",
        "TKGeomBase",
        "TKMath",
        "TKernel",
    ] {
        if has_lib(lib) {
            println!("cargo:rustc-link-lib=dylib={}", lib);
        }
    }

    println!("cargo:rustc-cfg=ufo_has_occt");
}

#[cfg(target_os = "windows")]
fn embed_windows_icon() {
    use std::path::{Path, PathBuf};

    let ico_path: Option<PathBuf> = if Path::new("assets/Logo.ico").exists() {
        Some(PathBuf::from("assets/Logo.ico"))
    } else if Path::new("assets/Logo.png").exists() {
        let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR not set"));
        let generated_ico = out_dir.join("ufo-neo.ico");
        match image::open("assets/Logo.png") {
            Ok(img) => {
                let resized = img.resize_exact(256, 256, image::imageops::FilterType::Lanczos3);
                match resized.save_with_format(&generated_ico, image::ImageFormat::Ico) {
                    Ok(()) => Some(generated_ico),
                    Err(e) => {
                        println!("cargo:warning=Failed to encode ufo-neo.ico from assets/Logo.png: {}", e);
                        None
                    }
                }
            }
            Err(e) => {
                println!("cargo:warning=Failed to open assets/Logo.png for Windows icon: {}", e);
                None
            }
        }
    } else {
        println!("cargo:warning=No assets/Logo.ico or assets/Logo.png found; Windows exe icon not embedded");
        None
    };

    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "Universal File Opener (UFO) - Neo");
    res.set("FileDescription", "Universal File Opener (UFO) - Neo");
    res.set("OriginalFilename", "ufo-neo.exe");
    if let Some(ref icon) = ico_path {
        if let Some(icon_str) = icon.to_str() {
            res.set_icon(icon_str);
        }
    }
    if let Err(e) = res.compile() {
        println!("cargo:warning=winresource compile failed: {}", e);
    }
}

&lt;!--
  NOTE FOR REPO OWNER:
  If your GitHub username or repository name differs from `Prince-E4R/UniversalFileOpener-Neo`,
  find-and-replace those two strings in the three links below (and in `index.html`).
--&gt;

&lt;div align=&quot;center&quot;&gt;

# Universal File Opener (UFO) — Neo

**This README is written for AI Agents.**  
If you are human, please proceed to the website — thanks.

&lt;br /&gt;

&lt;a href=&quot;https://prince-e4r.github.io/UniversalFileOpener-Neo/&quot;&gt;
  &lt;img src=&quot;assets/readme-images/go-to-website.png&quot; alt=&quot;Go to Website&quot; height=&quot;44&quot; /&gt;
&lt;/a&gt;
&amp;nbsp;
&lt;a href=&quot;https://prince-e4r.github.io/UniversalFileOpener-Neo/#download&quot;&gt;
  &lt;img src=&quot;assets/readme-images/go-to-downloads.png&quot; alt=&quot;Go to Downloads&quot; height=&quot;44&quot; /&gt;
&lt;/a&gt;
&amp;nbsp;
&lt;a href=&quot;https://github.com/Prince-E4R/UniversalFileOpener-Neo/releases/latest&quot;&gt;
  &lt;img src=&quot;assets/readme-images/go-to-releases.png&quot; alt=&quot;Go to Releases&quot; height=&quot;44&quot; /&gt;
&lt;/a&gt;

&lt;/div&gt;

---

# AI Agent Technical Reference

This section contains the concise architectural specification, invariants, file map, build commands, and known gotchas an AI agent needs to understand, modify, fork, extend, or debug **UFO - Neo** (`ufo-neo`).

## 1. Project Identity & Design Constraints
- **Name / Crate**: `ufo-neo` (`Cargo.toml` v`27.1.0`, display tag `v27.1`).
- **Stack**: Native Rust desktop app built on `eframe 0.31` / `egui 0.31` with `wgpu` GPU rendering. Zero webviews, zero Electron.
- **Scope**: Strictly **read-only universal file viewer** (no file-editing features planned). Full clean build directory stays **< 4 GB**.
- **Windowing**: Frameless OS window (`.with_decorations(false)`) with custom drag/resize edges, tear-off multi-window tabs (`ipc.rs`), fullscreen (`F11`), and `#![windows_subsystem = "windows"]` in `src/main.rs` (no background console window on Windows).
- **OS Integration**: `build.rs` embeds `assets/Logo.png` as a Windows `.ico` resource so Explorer & "Open With" display the app icon. `src/os_integration.rs` handles CLI file opening and platform integration.
- **Theme Contract**: Two-color **Primary (Accent) / Canvas** Swiss industrial palette (`src/theme.rs`, `Palette` struct). Every UI surface—including sidebar, topbar, ViewCube, Zebra analyzer, and PowerPoint viewer—must derive colors from `Palette` (`p.bg_canvas`, `p.bg_surface`, `p.bg_surface_alt`, `p.accent`, `p.on_accent`, `p.text_primary`, `p.text_muted`, `p.border_strong`, `p.is_dark`). Do not hardcode light/dark grays.
- **Packaging Rule**: Exclude `assets/` when exporting source-only patches if requested by the owner; CI release archives package binaries + required native DLLs/shared libs.

## 2. Repository Layout & Module Map

```text
.
├── Cargo.toml                        # Dependencies & crate metadata (v27.1.0)
├── build.rs                          # Windows icon embedding + optional OCCT C++ bridge build
├── native/occt_bridge.cpp            # Optional OpenCASCADE C++ helper bridge
├── .github/workflows/release.yml     # Independent Win/Linux/macOS CI release pipeline
├── index.html                        # GitHub Pages landing site (live GitHub Releases fetch)
├── assets/
│   ├── Logo.svg / Logo.png           # Vector & raster app icon
│   ├── fonts/                        # Syne-Bold, SpaceGrotesk-Regular, RobotoMono-Regular (+ optional ZenDots-Regular.ttf)
│   ├── readme-images/                # README CTA button PNGs
│   └── screenshots/                  # Feature showcase PNGs used by index.html
└── src/
    ├── main.rs                       # Entrypoint, windows_subsystem, eframe/wgpu bootstrap
    ├── app.rs                        # UfoApp state, tabs, async 3D mpsc polling, window chrome, shortcuts
    ├── detector.rs                   # Magic-byte + extension classifier (1,000+ extensions -> FileFormat)
    ├── encoding.rs                   # UTF-8/UTF-16/legacy text decoding & line-ending detection
    ├── metadata.rs                   # File metadata, size, timestamps, permissions
    ├── theme.rs                      # Two-color Palette generator, ThemeConfig, custom font loader, movable dialog
    ├── spring.rs                     # Critically damped springs (SpringF32, SpringVec2) & tooltip tracking
    ├── image_cache.rs                # LRU / texture caching utilities
    ├── ipc.rs                        # Multi-window spawn & tab handoff
    ├── os_integration.rs             # File association / Open With / shell helpers
    ├── ui/
    │   ├── landing.rs                # Empty-state "OPEN ANYTHING" dropzone
    │   ├── sidebar.rs                # Right inspector panel (format controls, 3D/Image/Audio/Video/CAD options)
    │   └── topbar.rs                 # Frameless header, tab bar, bottom status/quick-action bar
    └── viewers/
        ├── text_common.rs            # Shared code/text rendering, syntax highlighting, find bar, minimap
        ├── markdown.rs / html.rs / markup.rs / rtf.rs / structured.rs / log_viewer.rs / web_dev_viewer.rs
        ├── pdf_viewer.rs             # Pure-Rust PDF rendering via `hayro`
        ├── office_viewer.rs / office_convert.rs  # DOCX, XLSX, PPTX, ODT/ODS/ODP, CSV
        ├── image_decode.rs / image_viewer.rs     # Raster/HDR/EXR/JXL/PSD/ICO + 3D/HDRI 360° sphere viewer
        ├── vector_decode.rs / figma_decode.rs    # SVG, EPS, AI, Figma
        ├── audio_viewer.rs           # `rodio` + `symphonia` playback + live spectrum visualizer
        ├── video_viewer.rs / video_crt_wgpu.rs   # Video playback + GPU WGPU CRT/CCTV shader pipeline
        ├── media_probe.rs            # Container/codec metadata probing
        ├── font_viewer.rs            # TTF/OTF/WOFF glyph grid & individual glyph metrics inspector
        ├── model3d_decode.rs         # GLB/glTF, OBJ, FBX, STL, PLY, USD, 3MF, Gaussian Splats, animations
        ├── cad_decode.rs             # Pure-Rust STEP B-Rep (Surface Based & Model Based), IGES, DXF, G-Code
        ├── model3d_wgpu.rs           # WGPU MSAA 4x PBR/Solid/Zebra/XRay/Wireframe/Points/Grid renderer
        ├── model3d_viewer.rs         # 3D viewport, quaternion camera, 18 NavPreset3D + Fly, ViewCube, CPU fallback
        ├── archive_security_viewer.rs # ZIP/7Z/TAR/GZ/APK/JAR internal browsing + click-to-open inner files
        ├── binary_viewer.rs          # Hex dump, PE/ELF/Mach-O headers, sections, strings
        ├── data_viewer.rs            # SQLite, Parquet, Arrow, NPY, Safetensors, JSON/CSV tables
        ├── electronics_viewer.rs     # KiCad, Gerber, VCD, HEX, UF2
        └── system_viewer.rs          # Registry, plist, desktop/service/system files
```

## 3. Critical Engineering Invariants & Gotchas
1. **`egui 0.31` Context Deadlock Rule**:
   - **NEVER** call `ui.ctx().wants_keyboard_input()`, `resp.dragged_by(...)`, or any method locking `egui::Context` *inside* `ui.ctx().input(|i| ...)`. Doing so causes an immediate re-entrant `RwLock` deadlock ("Not Responding"). Always read `resp.*` and `ui.ctx().wants_keyboard_input()` **before** entering `.input(|i| ...)`.
2. **Async 3D / CAD Decoding (`src/app.rs`)**:
   - `FileFormat::Model3D` files are always decoded on a background thread (`std::thread::spawn` + `mpsc::channel`) and polled via `try_recv()` in `UfoApp::update` so large meshes and STEP tessellation never freeze the UI thread.
   - `OpenTab` stores the file path at `tab.metadata.path` (not `tab.path`).
3. **3D & CAD Pipeline Details**:
   - **STEP Dual Algorithms (`StepMeshAlgorithm`)**:
     - `SurfaceBased` (`decode_step_brep`): Independent pure-Rust trimmed NURBS baker (unwraps `SURFACE_CURVE`/`SEAM_CURVE`, rational NURBS, Gauss-Newton UV projection, Bowyer-Watson Delaunay, populates `SubMesh::surface_ids` per `ADVANCED_FACE`).
     - `ModelBased` (`decode_step_model_based_clonephaze`): Closed welded triangular mesh (Clonephaze-style).
     - Both support STEP AP214/AP242 RGBA color & `SURFACE_STYLE_TRANSPARENT` alpha splitting (`AlphaMode3D::Blend`).
   - **GLB / glTF Loading**: Preserves raw 4×4 `SceneNode3D::local_matrix`, applies glTF 2.0 bind-pose skinning ignoring node transform, flips winding on negative-determinant transforms, and uses cofactor normal matrices.
   - **Shading & Color Overrides**: `ShadingMode` (`Textured`, `Solid`, `Zebra`, `Wireframe`, `XRay`, `Points`, `SkeletonOnly`) + `ColorOverrideMode` (`Default`, `Theme`, `Custom`, `Random`) + `themed_color_mode` (shades of `p.accent` for Random; `p.accent` + `p.bg_canvas` for Themed Zebra). Random colors group by `surface_ids` (STEP Surface Based), single solid (STEP Model Based), or position-welded Union-Find disconnected islands (`compute_mesh_island_ids`) for GLB/OBJ/FBX/STL.
   - **GPU Cache Key**: Whenever adding visual state that alters vertex buffers in `model3d_wgpu.rs`, hash it in `compute_model_cache_key`.
   - **Navigation (`NavPreset3D`)**: 18 presets (`OpenSCAD`, `Blender`, `GodotOrbit`, `GodotFly`, `Maya`, `Cinema4D`, `Fusion`, `Onshape`, `SolidWorks`, `Creo`, `Catia`, `Nx`, `Inventor`, `Alias`, `Tinkercad`, `FreeCAD`, `Hfss`, `Touchpad`) + Fly (`WASD` + `Space` + `Ctrl` + `Shift` + Right-Click), shared via `resolve_nav_drag_action` between `model3d_viewer.rs` and `image_viewer.rs` (3D/HDRI 360°).
4. **Video CRT / CCTV Shader**:
   - Runs on WGPU (`src/viewers/video_crt_wgpu.rs`) instead of per-pixel CPU loops to keep CPU usage low during playback.
5. **Known Format Limitations**:
   - Proprietary binary formats (`.blend`, `.dwg`, `.c4d`, `.max`, `.psd`, `.uasset`, `.sldprt`, etc.) have partial/experimental parsers or metadata-only inspection and may fail on complex files.

## 4. Extension Recipes for AI Agents
- **Add a new file extension**: Map it in `src/detector.rs` (`detect_format`), route its `FileFormat` variant in `src/app.rs` (`open_file` + central panel render), and add inspector controls in `src/ui/sidebar.rs`.
- **Add a new 3D shading mode**: Add variant to `ShadingMode` in `src/viewers/model3d_viewer.rs`, handle in `model3d_wgpu.rs` (`shading_num`, `fs_main` WGSL, batch draw check), CPU fallback in `model3d_viewer.rs`, and tooltip in `src/ui/sidebar.rs`.
- **Add a new navigation preset**: Add variant to `NavPreset3D` (`ALL`, `label`, `short_hint`) and `resolve_nav_drag_action` in `src/viewers/model3d_viewer.rs` — both 3D Model View and Image/HDRI 3D View inherit it automatically.
- **Update supported format table on website**: Edit the `STATUS_KEY` and `FORMAT_LIST` arrays at the top of `<script>` in `index.html`.

## 5. Build, Check & Release CI
```bash
# Fast type/borrow check
cargo check

# Optimized native release build
cargo build --release

# Run directly
cargo run --release -- /path/to/any/file
```
- **GitHub Actions (`.github/workflows/release.yml`)**: Triggered by tags matching `vXX.X`, `vXX.X-alpha`, `vXX.X-beta`, `vXX.X-pre`, or `vXX.X-rcX` (or manual `workflow_dispatch`). Builds Windows, Linux, and macOS in parallel with `fail-fast: false` so each OS uploads its release asset independently even if another platform fails.

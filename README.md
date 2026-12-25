# Universal File Opener (UFO) — Neo

**Phase 1 (v3): Frameless Chrome, Phosphor Icons, Rotated Display Type & Universal Text Engine**

A fast, native desktop universal file viewer written in pure Rust + `egui` / `eframe` — zero webviews, zero C/C++ build dependencies.

## What's New in Phase 1 v3
- **Frameless Window Chrome**: Removed the native OS title bar (`.with_decorations(false)`) and integrated native Minimize, Maximize/Restore, and Close controls directly into the top-right of the inspector sidebar (and topbar when the sidebar is collapsed).
- **Window Dragging, Edge Resizing & Fullscreen (`F11`)**:
  - Click and drag the top header bar or sidebar header strip in windowed mode to move the window; double-click to maximize/restore.
  - Drag any 5px window edge or corner to resize seamlessly in frameless mode.
  - Press `F11` (or click the fullscreen icon in the topbar) to toggle true fullscreen.
- **Redesigned Right Inspector Card**:
  - Heavy section rules paired with hairline technical sub-rules and bracketed telemetry tags (`[01]`, `[FN]`, `[FT]`, `[ENC]`, etc.).
  - Chamfered beveled accent toggle tab protruding from the left edge of the sidebar (replacing the old `»` arrow).
  - Double-beveled system card and true **90° clockwise-rotated** `S Y S T E M` / `M E T A D A T A` display rail.
- **Phosphor Icon Pack (`egui-phosphor`)**: Crisp vector icons across window controls, topbar actions, sidebar toggle, and landing dropzone.
- **Display & UI Typography (Zen Dots Ready)**:
  - Bundled `Syne-Bold` (geometric display), `SpaceGrotesk-Regular` (UI), and `RobotoMono-Regular` (code/mono).
  - **Drop-in Zen Dots support**: Download `ZenDots-Regular.ttf` (from Google Fonts) and place it in `assets/fonts/ZenDots-Regular.ttf` — UFO Neo automatically detects and loads it at startup for `UNIVERSAL FILE OPENER`, `SYSTEM`, `METADATA`, and `OPEN ANYTHING`.

## Supported Phase 1 Formats
- **Plain & Structured Text**: `.txt`, `.log`, `.nfo`, `.cfg`, `.ini`, `.env`, `.gitignore`, etc.
- **Rich Markup (Rendered + Source)**: `.md`, `.markdown`, `.mdx`, `.html`, `.htm`, `.xhtml`, `.rst`, `.adoc`, `.asciidoc`, `.org`, `.rtf`, `.tex`, `.latex`, `.typ`, `.wiki`
  - Local relative images (`./img.png`, `assets/pic.jpg`) and inline `data:image/...;base64,...` render natively.
  - Clickable local file links open directly in a new UFO tab.
- **Structured Data & Communications**: `.eml`, `.mbox`, `.mht`, `.mhtml`, `.vcf`, `.ics`, `.ical`, `.vcs`, `.fb2`
- **Source Code**: Rust, Python, JS/TS, C/C++, Java, Go, JSON, YAML, TOML, SQL, CSS, Shell, XML, etc. with syntax highlighting, minimap, find-in-file (`Ctrl+F`), wrap toggle, and font zoom.

## Build & Run
```bash
cargo run --release
```

## Shortcuts
- `Ctrl+O` — Open file dialog
- `Ctrl+F` — Find in file
- `Ctrl+W` — Close current tab
- `F11` — Toggle fullscreen
- `Esc` — Close find bar

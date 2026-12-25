# Universal File Opener (UFO) - Neo

![UFO-Neo Logo](../assets/Logo.png)

Welcome to **UFO-Neo Phase 1** — a fast, native `egui` file viewer with local image and connected link support.

Try clicking a connected local file: [Open Sample HTML](./sample.html) or [Open Sample Log](./sample.log).

## Features Implemented

- [x] Pitch-black / Light canvas with customizable Dark & Light accent color picker
- [x] Rich Markdown, MDX, HTML, RST, AsciiDoc, Org-mode, LaTeX, Typst & Wiki rendering
- [x] Local relative image & base64 inline image rendering
- [x] Native RTF, EML, MBOX, vCard, iCalendar, FB2 & CP437 NFO decoders
- [ ] Phase 2: Binary Documents (PDF, DOCX, EPUB) & Standalone Images

> "An extension is only a clue. Inspect magic bytes, metadata, and internal structure."

### Benchmark Table

| Engine | Startup | Memory | WebView |
| --- | --- | --- | --- |
| Tauri v1 | ~450 ms | ~140 MB | Required |
| UFO-Neo (egui) | ~25 ms | ~18 MB | None |

```rust
pub fn open_anything(path: &std::path::Path) -> Result<(), String> {
    println!("Opening {:?} natively in UFO-Neo!", path);
    Ok(())
}
```

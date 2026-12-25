use crate::detector::TextKind;

#[derive(Debug, Clone)]
pub struct DecodedText {
    pub text: String,
    pub encoding_name: String,
    pub line_ending: String,
}

/// Decode raw file bytes into UTF-8 text with automatic encoding detection.
/// `.nfo` files use IBM CP437 decoding when not valid UTF-8 so box-drawing art renders accurately.
pub fn decode_bytes(bytes: &[u8], kind: TextKind) -> DecodedText {
    let (raw, encoding_name) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        (
            String::from_utf8_lossy(&bytes[3..]).into_owned(),
            "UTF-8 (BOM)".to_string(),
        )
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        (cow.into_owned(), "UTF-16 LE".to_string())
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        (cow.into_owned(), "UTF-16 BE".to_string())
    } else if let Ok(valid_utf8) = std::str::from_utf8(bytes) {
        (valid_utf8.to_string(), "UTF-8".to_string())
    } else if kind == TextKind::Nfo {
        (decode_cp437(bytes), "CP437 (DOS / NFO)".to_string())
    } else {
        let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
        (cow.into_owned(), "Windows-1252".to_string())
    };

    let line_ending = detect_line_endings(&raw);
    // Normalize internal newlines to `\n` for uniform rendering while preserving detected label.
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");

    DecodedText {
        text: normalized,
        encoding_name,
        line_ending,
    }
}

fn detect_line_endings(s: &str) -> String {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                crlf += 1;
                i += 2;
                continue;
            } else {
                cr += 1;
            }
        } else if bytes[i] == b'\n' {
            lf += 1;
        }
        i += 1;
    }

    match (crlf > 0, lf > 0, cr > 0) {
        (false, false, false) => "NONE".into(),
        (false, true, false) => "LF / UNIX".into(),
        (true, false, false) => "CRLF / WIN".into(),
        (false, false, true) => "CR / MAC".into(),
        _ => "MIXED".into(),
    }
}

/// Complete IBM Code Page 437 upper-128 table for authentic `.nfo` ASCII/ANSI art rendering.
const CP437_HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å',
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ',
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»',
    '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐',
    '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧',
    '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀',
    'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩',
    '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{00A0}',
];

fn decode_cp437(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else {
            out.push(CP437_HIGH[(b - 0x80) as usize]);
        }
    }
    out
}

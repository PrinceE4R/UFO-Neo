//! Lightweight, strictly bounded pure-Rust 3D mesh parsers & CPU isometric rasterizer
//! for `ufo_neo_thumb.dll` (zero child processes, zero GPU drivers).

use base64::Engine;
use std::io::{Cursor, Read};

const MAX_VERTS: usize = 250_000;
const MAX_TRIS: usize = 150_000;
const MAX_DRAW_TRIS: usize = 35_000;
const MAX_XML_BYTES: u64 = 6 * 1024 * 1024;
const MAX_BIN_BYTES: usize = 16 * 1024 * 1024;

pub struct ThumbMesh {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub colors: Vec<[u8; 3]>,
    pub base_color: [f32; 3],
}

impl ThumbMesh {
    fn new(base_color: [f32; 3]) -> Self {
        Self {
            positions: Vec::new(),
            indices: Vec::new(),
            colors: Vec::new(),
            base_color,
        }
    }
}

pub fn render_mesh_thumbnail(bytes: &[u8], ext: &str, vw: usize, vh: usize) -> Option<Vec<u8>> {
    let mesh = match ext {
        "stl" => parse_stl(bytes),
        "obj" => parse_obj(bytes),
        "ply" => parse_ply(bytes),
        "off" => parse_off(bytes),
        "3mf" => parse_3mf(bytes),
        "glb" | "vrm" => parse_glb(bytes),
        "gltf" => {
            if bytes.starts_with(b"glTF") {
                parse_glb(bytes)
            } else {
                parse_gltf_embedded(bytes)
            }
        }
        _ => {
            if bytes.starts_with(b"glTF") {
                parse_glb(bytes)
            } else {
                None
            }
        }
    }?;
    if mesh.positions.is_empty() {
        return None;
    }
    let mut fb = vec![0u8; vw * vh * 4];
    if rasterize_mesh_iso(&mesh, &mut fb, vw, vh) {
        Some(fb)
    } else {
        None
    }
}

#[inline]
fn finite3(p: [f32; 3]) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[2].is_finite()
}

fn parse_stl(bytes: &[u8]) -> Option<ThumbMesh> {
    if bytes.len() >= 84 {
        let tri_count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        let expected = 84u64.saturating_add((tri_count as u64).saturating_mul(50));
        if tri_count > 0 && expected == bytes.len() as u64 {
            let mut m = ThumbMesh::new([0.78, 0.84, 0.90]);
            let step = (tri_count / MAX_TRIS).max(1);
            let cap = (tri_count / step).min(MAX_TRIS);
            m.positions.reserve(cap * 3);
            m.indices.reserve(cap * 3);
            let mut ti = 0usize;
            while ti < tri_count && m.indices.len() / 3 < MAX_TRIS {
                let off = 84 + ti * 50 + 12;
                let mut tri = [[0.0f32; 3]; 3];
                let mut ok = true;
                for v in 0..3 {
                    let b = off + v * 12;
                    let p = [
                        f32::from_le_bytes([bytes[b], bytes[b + 1], bytes[b + 2], bytes[b + 3]]),
                        f32::from_le_bytes([bytes[b + 4], bytes[b + 5], bytes[b + 6], bytes[b + 7]]),
                        f32::from_le_bytes([bytes[b + 8], bytes[b + 9], bytes[b + 10], bytes[b + 11]]),
                    ];
                    if !finite3(p) {
                        ok = false;
                        break;
                    }
                    tri[v] = p;
                }
                if ok {
                    let base = m.positions.len() as u32;
                    m.positions.extend_from_slice(&tri);
                    m.indices.extend_from_slice(&[base, base + 1, base + 2]);
                }
                ti += step;
            }
            return if m.indices.len() >= 3 { Some(m) } else { None };
        }
    }

    // ASCII STL fallback
    let text = std::str::from_utf8(&bytes[..bytes.len().min(MAX_BIN_BYTES)]).ok()?;
    let mut m = ThumbMesh::new([0.78, 0.84, 0.90]);
    let mut tri_verts = Vec::with_capacity(3);
    for line in text.lines() {
        let lt = line.trim();
        if let Some(rest) = lt.strip_prefix("vertex") {
            let mut it = rest.split_whitespace();
            if let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next()) {
                if let (Ok(fx), Ok(fy), Ok(fz)) = (x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>()) {
                    let p = [fx, fy, fz];
                    if finite3(p) {
                        tri_verts.push(p);
                        if tri_verts.len() == 3 {
                            if m.indices.len() / 3 >= MAX_TRIS {
                                break;
                            }
                            let base = m.positions.len() as u32;
                            m.positions.extend_from_slice(&tri_verts);
                            m.indices.extend_from_slice(&[base, base + 1, base + 2]);
                            tri_verts.clear();
                        }
                    }
                }
            }
        } else if lt.starts_with("endloop") {
            tri_verts.clear();
        }
    }
    if m.indices.len() >= 3 { Some(m) } else { None }
}

fn parse_obj(bytes: &[u8]) -> Option<ThumbMesh> {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_BIN_BYTES)]);
    let mut m = ThumbMesh::new([0.82, 0.85, 0.90]);
    let mut poly: Vec<u32> = Vec::with_capacity(8);
    for line in text.lines() {
        let lt = line.trim();
        if let Some(rest) = lt.strip_prefix("v ") {
            if m.positions.len() >= MAX_VERTS {
                continue;
            }
            let mut it = rest.split_whitespace();
            if let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next()) {
                if let (Ok(fx), Ok(fy), Ok(fz)) = (x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>()) {
                    let p = [fx, fy, fz];
                    if finite3(p) {
                        m.positions.push(p);
                    }
                }
            }
        } else if let Some(rest) = lt.strip_prefix("f ") {
            if m.indices.len() / 3 >= MAX_TRIS {
                continue;
            }
            poly.clear();
            let vlen = m.positions.len() as isize;
            for tok in rest.split_whitespace() {
                let first = tok.split('/').next().unwrap_or("");
                if let Ok(raw) = first.parse::<isize>() {
                    let idx = if raw > 0 { raw - 1 } else if raw < 0 { vlen + raw } else { continue };
                    if idx >= 0 && idx < vlen {
                        poly.push(idx as u32);
                    }
                }
            }
            for i in 1..poly.len().saturating_sub(1) {
                if m.indices.len() / 3 >= MAX_TRIS {
                    break;
                }
                m.indices.extend_from_slice(&[poly[0], poly[i], poly[i + 1]]);
            }
        }
    }
    if !m.positions.is_empty() { Some(m) } else { None }
}

fn parse_ply(bytes: &[u8]) -> Option<ThumbMesh> {
    let header_end = bytes
        .windows(11)
        .position(|w| w == b"end_header\n")
        .map(|p| p + 11)
        .or_else(|| {
            bytes
                .windows(12)
                .position(|w| w == b"end_header\r\n")
                .map(|p| p + 12)
        })?;
    let header = std::str::from_utf8(&bytes[..header_end]).ok()?;
    let mut is_ascii = false;
    let mut is_bin_le = false;
    let mut v_count = 0usize;
    let mut f_count = 0usize;
    let mut cur_elem = 0u8; // 1=vertex, 2=face
    let mut v_props: Vec<(String, String)> = Vec::new();
    let mut f_cnt_size = 1usize;
    let mut f_idx_size = 4usize;

    for line in header.lines() {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        match toks[0] {
            "format" if toks.len() >= 2 => {
                is_ascii = toks[1] == "ascii";
                is_bin_le = toks[1] == "binary_little_endian";
            }
            "element" if toks.len() >= 3 => {
                if toks[1] == "vertex" {
                    cur_elem = 1;
                    v_count = toks[2].parse().unwrap_or(0).min(MAX_VERTS);
                } else if toks[1] == "face" {
                    cur_elem = 2;
                    f_count = toks[2].parse().unwrap_or(0).min(MAX_TRIS);
                } else {
                    cur_elem = 0;
                }
            }
            "property" if cur_elem == 1 && toks.len() >= 3 => {
                v_props.push((toks[1].to_string(), toks[2].to_string()));
            }
            "property" if cur_elem == 2 && toks.len() >= 5 && toks[1] == "list" => {
                f_cnt_size = ply_type_size(toks[2]).unwrap_or(1);
                f_idx_size = ply_type_size(toks[3]).unwrap_or(4);
            }
            _ => {}
        }
    }

    let ix = v_props.iter().position(|(_, n)| n == "x")?;
    let iy = v_props.iter().position(|(_, n)| n == "y")?;
    let iz = v_props.iter().position(|(_, n)| n == "z")?;
    let ir = v_props.iter().position(|(_, n)| n == "red" || n == "r");
    let ig = v_props.iter().position(|(_, n)| n == "green" || n == "g");
    let ib = v_props.iter().position(|(_, n)| n == "blue" || n == "b");

    let mut m = ThumbMesh::new([0.80, 0.85, 0.90]);
    let has_rgb = ir.is_some() && ig.is_some() && ib.is_some();

    if is_ascii {
        let body = std::str::from_utf8(&bytes[header_end..]).ok()?;
        let mut lines = body.lines().filter(|l| !l.trim().is_empty());
        for _ in 0..v_count {
            let Some(line) = lines.next() else { break };
            let toks: Vec<&str> = line.split_whitespace().collect();
            let (Some(xs), Some(ys), Some(zs)) = (toks.get(ix), toks.get(iy), toks.get(iz)) else {
                continue;
            };
            if let (Ok(x), Ok(y), Ok(z)) = (xs.parse::<f32>(), ys.parse::<f32>(), zs.parse::<f32>()) {
                if finite3([x, y, z]) {
                    m.positions.push([x, y, z]);
                    if has_rgb {
                        let r = toks.get(ir.unwrap()).and_then(|s| s.parse::<f32>().ok()).unwrap_or(200.0);
                        let g = toks.get(ig.unwrap()).and_then(|s| s.parse::<f32>().ok()).unwrap_or(200.0);
                        let b = toks.get(ib.unwrap()).and_then(|s| s.parse::<f32>().ok()).unwrap_or(200.0);
                        m.colors.push([r.clamp(0.0, 255.0) as u8, g.clamp(0.0, 255.0) as u8, b.clamp(0.0, 255.0) as u8]);
                    }
                }
            }
        }
        let vlen = m.positions.len();
        for _ in 0..f_count {
            if m.indices.len() / 3 >= MAX_TRIS {
                break;
            }
            let Some(line) = lines.next() else { break };
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.len() < 4 {
                continue;
            }
            let n = toks[0].parse::<usize>().unwrap_or(0).min(toks.len() - 1);
            if n >= 3 {
                let idxs: Vec<u32> = toks[1..=n]
                    .iter()
                    .filter_map(|s| s.parse::<usize>().ok())
                    .filter(|&i| i < vlen)
                    .map(|i| i as u32)
                    .collect();
                for i in 1..idxs.len().saturating_sub(1) {
                    m.indices.extend_from_slice(&[idxs[0], idxs[i], idxs[i + 1]]);
                }
            }
        }
    } else if is_bin_le {
        let mut off = header_end;
        let prop_offs: Vec<(usize, &str)> = {
            let mut acc = 0usize;
            let mut out = Vec::with_capacity(v_props.len());
            for (ty, _) in &v_props {
                out.push((acc, ty.as_str()));
                acc += ply_type_size(ty)?;
            }
            out
        };
        let stride: usize = v_props.iter().filter_map(|(t, _)| ply_type_size(t)).sum();
        if stride == 0 {
            return None;
        }
        for _ in 0..v_count {
            if off + stride > bytes.len() {
                break;
            }
            let row = &bytes[off..off + stride];
            let x = read_ply_f32(row, prop_offs[ix].0, prop_offs[ix].1);
            let y = read_ply_f32(row, prop_offs[iy].0, prop_offs[iy].1);
            let z = read_ply_f32(row, prop_offs[iz].0, prop_offs[iz].1);
            if finite3([x, y, z]) {
                m.positions.push([x, y, z]);
                if has_rgb {
                    let r = read_ply_f32(row, prop_offs[ir.unwrap()].0, prop_offs[ir.unwrap()].1).clamp(0.0, 255.0) as u8;
                    let g = read_ply_f32(row, prop_offs[ig.unwrap()].0, prop_offs[ig.unwrap()].1).clamp(0.0, 255.0) as u8;
                    let b = read_ply_f32(row, prop_offs[ib.unwrap()].0, prop_offs[ib.unwrap()].1).clamp(0.0, 255.0) as u8;
                    m.colors.push([r, g, b]);
                }
            }
            off += stride;
        }
        let vlen = m.positions.len();
        for _ in 0..f_count {
            if m.indices.len() / 3 >= MAX_TRIS || off + f_cnt_size > bytes.len() {
                break;
            }
            let n = match f_cnt_size {
                1 => bytes[off] as usize,
                2 => u16::from_le_bytes([bytes[off], bytes[off + 1]]) as usize,
                4 => u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as usize,
                _ => break,
            };
            off += f_cnt_size;
            if n > 32 || off + n * f_idx_size > bytes.len() {
                break;
            }
            let mut idxs = Vec::with_capacity(n);
            for k in 0..n {
                let p = off + k * f_idx_size;
                let idx = match f_idx_size {
                    2 => u16::from_le_bytes([bytes[p], bytes[p + 1]]) as usize,
                    4 => u32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]) as usize,
                    _ => break,
                };
                if idx < vlen {
                    idxs.push(idx as u32);
                }
            }
            off += n * f_idx_size;
            for i in 1..idxs.len().saturating_sub(1) {
                m.indices.extend_from_slice(&[idxs[0], idxs[i], idxs[i + 1]]);
            }
        }
    } else {
        return None;
    }

    if !m.positions.is_empty() { Some(m) } else { None }
}

fn ply_type_size(t: &str) -> Option<usize> {
    match t {
        "char" | "uchar" | "int8" | "uint8" => Some(1),
        "short" | "ushort" | "int16" | "uint16" => Some(2),
        "int" | "uint" | "float" | "int32" | "uint32" | "float32" => Some(4),
        "double" | "float64" => Some(8),
        _ => None,
    }
}

fn read_ply_f32(row: &[u8], off: usize, t: &str) -> f32 {
    match t {
        "float" | "float32" if off + 4 <= row.len() => {
            f32::from_le_bytes([row[off], row[off + 1], row[off + 2], row[off + 3]])
        }
        "double" | "float64" if off + 8 <= row.len() => f64::from_le_bytes([
            row[off], row[off + 1], row[off + 2], row[off + 3],
            row[off + 4], row[off + 5], row[off + 6], row[off + 7],
        ]) as f32,
        "uchar" | "uint8" if off < row.len() => row[off] as f32,
        "char" | "int8" if off < row.len() => row[off] as i8 as f32,
        "int" | "int32" if off + 4 <= row.len() => {
            i32::from_le_bytes([row[off], row[off + 1], row[off + 2], row[off + 3]]) as f32
        }
        "uint" | "uint32" if off + 4 <= row.len() => {
            u32::from_le_bytes([row[off], row[off + 1], row[off + 2], row[off + 3]]) as f32
        }
        _ => 0.0,
    }
}

fn parse_off(bytes: &[u8]) -> Option<ThumbMesh> {
    let text = std::str::from_utf8(&bytes[..bytes.len().min(MAX_BIN_BYTES)]).ok()?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let first = lines.next()?;
    let counts_line = if first == "OFF" { lines.next()? } else if let Some(rest) = first.strip_prefix("OFF") { rest.trim() } else { return None };
    let mut ci = counts_line.split_whitespace();
    let nv = ci.next()?.parse::<usize>().ok()?.min(MAX_VERTS);
    let nf = ci.next()?.parse::<usize>().ok()?.min(MAX_TRIS);
    let mut m = ThumbMesh::new([0.80, 0.85, 0.90]);
    for _ in 0..nv {
        let Some(l) = lines.next() else { break };
        let mut it = l.split_whitespace();
        if let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next()) {
            if let (Ok(fx), Ok(fy), Ok(fz)) = (x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>()) {
                if finite3([fx, fy, fz]) {
                    m.positions.push([fx, fy, fz]);
                }
            }
        }
    }
    let vlen = m.positions.len();
    for _ in 0..nf {
        let Some(l) = lines.next() else { break };
        let toks: Vec<&str> = l.split_whitespace().collect();
        if toks.len() < 4 { continue; }
        let n = toks[0].parse::<usize>().unwrap_or(0).min(toks.len() - 1);
        let idxs: Vec<u32> = toks[1..=n].iter().filter_map(|s| s.parse::<usize>().ok()).filter(|&i| i < vlen).map(|i| i as u32).collect();
        for i in 1..idxs.len().saturating_sub(1) {
            if m.indices.len() / 3 >= MAX_TRIS { break; }
            m.indices.extend_from_slice(&[idxs[0], idxs[i], idxs[i + 1]]);
        }
    }
    if m.indices.len() >= 3 { Some(m) } else { None }
}

fn parse_3mf(bytes: &[u8]) -> Option<ThumbMesh> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let model_name = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .find(|n| n.to_ascii_lowercase().ends_with(".model"))?;
    let mut xml = String::new();
    zip.by_name(&model_name).ok()?.take(MAX_XML_BYTES).read_to_string(&mut xml).ok()?;
    let mut r = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut m = ThumbMesh::new([0.78, 0.85, 0.90]);
    let mut obj_base = 0u32;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) if e.local_name().as_ref() == b"vertices" => {
                obj_base = m.positions.len() as u32;
            }
            Ok(quick_xml::events::Event::Empty(e)) | Ok(quick_xml::events::Event::Start(e)) => {
                match e.local_name().as_ref() {
                    b"vertex" if m.positions.len() < MAX_VERTS => {
                        let (mut x, mut y, mut z) = (0.0f32, 0.0f32, 0.0f32);
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"x" => x = String::from_utf8_lossy(&a.value).parse().unwrap_or(0.0),
                                b"y" => y = String::from_utf8_lossy(&a.value).parse().unwrap_or(0.0),
                                b"z" => z = String::from_utf8_lossy(&a.value).parse().unwrap_or(0.0),
                                _ => {}
                            }
                        }
                        if finite3([x, y, z]) {
                            m.positions.push([x, y, z]);
                        }
                    }
                    b"triangle" if m.indices.len() / 3 < MAX_TRIS => {
                        let (mut v1, mut v2, mut v3) = (0u32, 0u32, 0u32);
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                b"v1" => v1 = String::from_utf8_lossy(&a.value).parse().unwrap_or(0),
                                b"v2" => v2 = String::from_utf8_lossy(&a.value).parse().unwrap_or(0),
                                b"v3" => v3 = String::from_utf8_lossy(&a.value).parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                        let (i0, i1, i2) = (obj_base + v1, obj_base + v2, obj_base + v3);
                        let max_v = m.positions.len() as u32;
                        if i0 < max_v && i1 < max_v && i2 < max_v {
                            m.indices.extend_from_slice(&[i0, i1, i2]);
                        }
                    }
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    if m.indices.len() >= 3 { Some(m) } else { None }
}

fn parse_glb(bytes: &[u8]) -> Option<ThumbMesh> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return None;
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 2 {
        return None;
    }
    let total_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let limit = total_len.min(bytes.len());
    let mut off = 12usize;
    let mut json_slice: Option<&[u8]> = None;
    let mut bin_slice: Option<&[u8]> = None;
    while off + 8 <= limit {
        let chunk_len = u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]) as usize;
        let chunk_type = u32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]);
        off += 8;
        if off + chunk_len > limit {
            break;
        }
        if chunk_type == 0x4E4F534A {
            json_slice = Some(&bytes[off..off + chunk_len]);
        } else if chunk_type == 0x004E4942 {
            bin_slice = Some(&bytes[off..off + chunk_len]);
        }
        off += chunk_len;
    }
    let json: serde_json::Value = serde_json::from_slice(json_slice?).ok()?;
    extract_gltf_mesh(&json, bin_slice?)
}

fn parse_gltf_embedded(bytes: &[u8]) -> Option<ThumbMesh> {
    let json: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let uri = json.get("buffers")?.get(0)?.get("uri")?.as_str()?;
    let b64 = uri.split_once(";base64,")?.1;
    let bin = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    if bin.len() > MAX_BIN_BYTES {
        return None;
    }
    extract_gltf_mesh(&json, &bin)
}

fn extract_gltf_mesh(json: &serde_json::Value, bin: &[u8]) -> Option<ThumbMesh> {
    let accessors = json.get("accessors")?.as_array()?;
    let views = json.get("bufferViews")?.as_array()?;
    let meshes = json.get("meshes")?.as_array()?;
    let materials = json.get("materials").and_then(|v| v.as_array());

    let mut out = ThumbMesh::new([0.82, 0.85, 0.90]);
    for mesh in meshes {
        let Some(prims) = mesh.get("primitives").and_then(|v| v.as_array()) else { continue };
        for prim in prims {
            if out.positions.len() >= MAX_VERTS || out.indices.len() / 3 >= MAX_TRIS {
                break;
            }
            let mode = prim.get("mode").and_then(|v| v.as_u64()).unwrap_or(4);
            if mode != 4 {
                continue;
            }
            let Some(pos_idx) = prim.get("attributes").and_then(|a| a.get("POSITION")).and_then(|v| v.as_u64()) else { continue };
            let Some(pos_acc) = accessors.get(pos_idx as usize) else { continue };
            let Some(verts) = read_gltf_vec3(pos_acc, views, bin) else { continue };
            if verts.is_empty() {
                continue;
            }
            let col = prim
                .get("material")
                .and_then(|v| v.as_u64())
                .and_then(|mi| materials.and_then(|ms| ms.get(mi as usize)))
                .and_then(|mat| mat.get("pbrMetallicRoughness"))
                .and_then(|pbr| pbr.get("baseColorFactor"))
                .and_then(|f| f.as_array())
                .map(|arr| {
                    let r = arr.first().and_then(|v| v.as_f64()).unwrap_or(0.82) as f32;
                    let g = arr.get(1).and_then(|v| v.as_f64()).unwrap_or(0.85) as f32;
                    let b = arr.get(2).and_then(|v| v.as_f64()).unwrap_or(0.90) as f32;
                    [(r.clamp(0.0, 1.0) * 255.0) as u8, (g.clamp(0.0, 1.0) * 255.0) as u8, (b.clamp(0.0, 1.0) * 255.0) as u8]
                })
                .unwrap_or([210, 218, 230]);

            let base = out.positions.len() as u32;
            let room = MAX_VERTS.saturating_sub(out.positions.len());
            let take_v = verts.len().min(room);
            out.positions.extend_from_slice(&verts[..take_v]);
            out.colors.extend(std::iter::repeat(col).take(take_v));

            if let Some(ind_idx) = prim.get("indices").and_then(|v| v.as_u64()) {
                if let Some(ind_acc) = accessors.get(ind_idx as usize) {
                    if let Some(idxs) = read_gltf_indices(ind_acc, views, bin) {
                        for tri in idxs.chunks_exact(3) {
                            if out.indices.len() / 3 >= MAX_TRIS { break; }
                            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                            if a < take_v && b < take_v && c < take_v {
                                out.indices.extend_from_slice(&[base + tri[0], base + tri[1], base + tri[2]]);
                            }
                        }
                        continue;
                    }
                }
            }
            for i in (0..take_v).step_by(3) {
                if i + 2 >= take_v || out.indices.len() / 3 >= MAX_TRIS { break; }
                out.indices.extend_from_slice(&[base + i as u32, base + i as u32 + 1, base + i as u32 + 2]);
            }
        }
    }
    if out.indices.len() >= 3 { Some(out) } else { None }
}

fn read_gltf_vec3(acc: &serde_json::Value, views: &[serde_json::Value], bin: &[u8]) -> Option<Vec<[f32; 3]>> {
    if acc.get("componentType")?.as_u64()? != 5126 || acc.get("type")?.as_str()? != "VEC3" {
        return None;
    }
    let bv = views.get(acc.get("bufferView")?.as_u64()? as usize)?;
    if bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) != 0 {
        return None;
    }
    let bv_off = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let count = (acc.get("count")?.as_u64()? as usize).min(MAX_VERTS);
    let stride = bv.get("byteStride").and_then(|v| v.as_u64()).unwrap_or(12) as usize;
    if stride < 12 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    let start = bv_off.checked_add(acc_off)?;
    for i in 0..count {
        let p = start.checked_add(i.checked_mul(stride)?)?;
        if p + 12 > bin.len() { break; }
        let v = [
            f32::from_le_bytes([bin[p], bin[p + 1], bin[p + 2], bin[p + 3]]),
            f32::from_le_bytes([bin[p + 4], bin[p + 5], bin[p + 6], bin[p + 7]]),
            f32::from_le_bytes([bin[p + 8], bin[p + 9], bin[p + 10], bin[p + 11]]),
        ];
        if finite3(v) {
            out.push(v);
        } else {
            out.push([0.0, 0.0, 0.0]);
        }
    }
    Some(out)
}

fn read_gltf_indices(acc: &serde_json::Value, views: &[serde_json::Value], bin: &[u8]) -> Option<Vec<u32>> {
    let comp = acc.get("componentType")?.as_u64()?;
    let elem_sz = match comp { 5121 => 1, 5123 => 2, 5125 => 4, _ => return None };
    let bv = views.get(acc.get("bufferView")?.as_u64()? as usize)?;
    if bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) != 0 {
        return None;
    }
    let bv_off = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let count = (acc.get("count")?.as_u64()? as usize).min(MAX_TRIS * 3);
    let start = bv_off.checked_add(acc_off)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let p = start.checked_add(i.checked_mul(elem_sz)?)?;
        if p + elem_sz > bin.len() { break; }
        let idx = match comp {
            5121 => bin[p] as u32,
            5123 => u16::from_le_bytes([bin[p], bin[p + 1]]) as u32,
            5125 => u32::from_le_bytes([bin[p], bin[p + 1], bin[p + 2], bin[p + 3]]),
            _ => break,
        };
        out.push(idx);
    }
    Some(out)
}

fn bounds_center_radius(pts: &[[f32; 3]]) -> Option<([f32; 3], f32)> {
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    let mut any = false;
    for p in pts {
        if !finite3(*p) { continue; }
        for k in 0..3 { mn[k] = mn[k].min(p[k]); mx[k] = mx[k].max(p[k]); }
        any = true;
    }
    if !any { return None; }
    let c = [(mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5, (mn[2] + mx[2]) * 0.5];
    let ext = [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]];
    let r = (ext[0] * ext[0] + ext[1] * ext[1] + ext[2] * ext[2]).sqrt() * 0.5;
    Some((c, r.max(1e-5)))
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
#[inline]
fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = dot3(v, v).sqrt();
    if l > 1e-6 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 1.0, 0.0] }
}

pub fn rasterize_mesh_iso(mesh: &ThumbMesh, fb: &mut [u8], w: usize, h: usize) -> bool {
    let Some((center, radius)) = bounds_center_radius(&mesh.positions) else { return false };
    let inv_r = 1.0 / radius;
    let mut zbuf = vec![f32::INFINITY; w * h];

    let (sy, cy) = 0.62_f32.sin_cos();
    let (sp, cp) = 0.40_f32.sin_cos();
    let right = [cy, 0.0, -sy];
    let up = [-sy * sp, cp, -cy * sp];
    let dir = [sy * cp, sp, cy * cp];
    let cam_dist = 2.65_f32;
    let scale = (w.min(h) as f32) * 0.94;
    let (cx, cy_s) = (w as f32 * 0.5, h as f32 * 0.5);

    let project = |p: [f32; 3]| -> Option<(f32, f32, f32)> {
        let np = [(p[0] - center[0]) * inv_r, (p[1] - center[1]) * inv_r, (p[2] - center[2]) * inv_r];
        let z = cam_dist - dot3(np, dir);
        if z < 0.15 { return None; }
        let persp = scale / z;
        Some((cx + dot3(np, right) * persp, cy_s - dot3(np, up) * persp, z))
    };

    let l_key = norm3([0.55, 0.82, 0.65]);
    let l_fill = norm3([-0.70, 0.35, -0.55]);
    let mut drew = false;

    let tri_count = mesh.indices.len() / 3;
    if tri_count > 0 {
        let step = (tri_count / MAX_DRAW_TRIS).max(1);
        for ti in (0..tri_count).step_by(step) {
            let (i0, i1, i2) = (mesh.indices[ti * 3] as usize, mesh.indices[ti * 3 + 1] as usize, mesh.indices[ti * 3 + 2] as usize);
            if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() || i2 >= mesh.positions.len() { continue; }
            let (p0, p1, p2) = (mesh.positions[i0], mesh.positions[i1], mesh.positions[i2]);
            let (Some(s0), Some(s1), Some(s2)) = (project(p0), project(p1), project(p2)) else { continue };
            let area = (s1.0 - s0.0) * (s2.1 - s0.1) - (s1.1 - s0.1) * (s2.0 - s0.0);
            if area.abs() < 0.1 { continue; }
            let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let mut n = norm3([e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]]);
            if dot3(n, dir) < 0.0 { n = [-n[0], -n[1], -n[2]]; }
            let base = mesh.colors.get(i0).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]).unwrap_or(mesh.base_color);
            let ndl1 = dot3(n, l_key).max(0.0);
            let ndl2 = dot3(n, l_fill).max(0.0);
            let rim = (1.0 - dot3(n, dir).max(0.0)).powf(2.6) * 0.24;
            let r = ((base[0] * (0.26 + 0.85 * ndl1 + 0.28 * ndl2) + 0.90 * rim).clamp(0.0, 1.0) * 255.0) as u8;
            let g = ((base[1] * (0.27 + 0.84 * ndl1 + 0.30 * ndl2) + 0.94 * rim).clamp(0.0, 1.0) * 255.0) as u8;
            let b = ((base[2] * (0.30 + 0.80 * ndl1 + 0.36 * ndl2) + 0.98 * rim).clamp(0.0, 1.0) * 255.0) as u8;
            let min_x = s0.0.min(s1.0).min(s2.0).floor().max(0.0) as usize;
            let max_x = (s0.0.max(s1.0).max(s2.0).ceil() as usize).min(w.saturating_sub(1));
            let min_y = s0.1.min(s1.1).min(s2.1).floor().max(0.0) as usize;
            let max_y = (s0.1.max(s1.1).max(s2.1).ceil() as usize).min(h.saturating_sub(1));
            let inv_a = 1.0 / area;
            for py in min_y..=max_y {
                let fy = py as f32 + 0.5;
                for px in min_x..=max_x {
                    let fx = px as f32 + 0.5;
                    let w0 = ((s1.0 - fx) * (s2.1 - fy) - (s1.1 - fy) * (s2.0 - fx)) * inv_a;
                    let w1 = ((s2.0 - fx) * (s0.1 - fy) - (s2.1 - fy) * (s0.0 - fx)) * inv_a;
                    if w0 >= 0.0 && w1 >= 0.0 && (1.0 - w0 - w1) >= 0.0 {
                        let z = w0 * s0.2 + w1 * s1.2 + (1.0 - w0 - w1) * s2.2;
                        let idx = py * w + px;
                        if z < zbuf[idx] {
                            zbuf[idx] = z;
                            let pi = idx * 4;
                            fb[pi] = r; fb[pi + 1] = g; fb[pi + 2] = b; fb[pi + 3] = 255;
                            drew = true;
                        }
                    }
                }
            }
        }
    }

    if !drew {
        let step = (mesh.positions.len() / 20_000).max(1);
        for (i, &pt) in mesh.positions.iter().enumerate().step_by(step) {
            if let Some((sx, sy, z)) = project(pt) {
                let c = mesh.colors.get(i).copied().unwrap_or([200, 220, 240]);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (tx, ty) = (sx as isize + dx, sy as isize + dy);
                        if tx >= 0 && ty >= 0 && (tx as usize) < w && (ty as usize) < h {
                            let idx = ty as usize * w + tx as usize;
                            if z < zbuf[idx] {
                                zbuf[idx] = z;
                                let pi = idx * 4;
                                fb[pi] = c[0]; fb[pi + 1] = c[1]; fb[pi + 2] = c[2]; fb[pi + 3] = 255;
                                drew = true;
                            }
                        }
                    }
                }
            }
        }
    }
    drew
}

/// Depth-cued isometric wireframe & point-cloud rasterizer for STEP / IGES / DXF previews.
pub fn rasterize_wireframe_iso(
    edges: &[([f32; 3], [f32; 3])],
    points: &[[f32; 3]],
    fb: &mut [u8],
    w: usize,
    h: usize,
) -> bool {
    let all_pts: Vec<[f32; 3]> = if !edges.is_empty() {
        let mut v = Vec::with_capacity(edges.len().min(60_000) * 2);
        let step = (edges.len() / 30_000).max(1);
        for &(a, b) in edges.iter().step_by(step) {
            v.push(a);
            v.push(b);
        }
        v
    } else {
        points.to_vec()
    };
    let Some((center, radius)) = bounds_center_radius(&all_pts) else { return false };
    let inv_r = 1.0 / radius;
    let (sy, cy) = 0.62_f32.sin_cos();
    let (sp, cp) = 0.42_f32.sin_cos();
    let right = [cy, 0.0, -sy];
    let up = [-sy * sp, cp, -cy * sp];
    let dir = [sy * cp, sp, cy * cp];
    let cam_dist = 2.65_f32;
    let scale = (w.min(h) as f32) * 0.92;
    let (cx, cy_s) = (w as f32 * 0.5, h as f32 * 0.5);

    let project = |p: [f32; 3]| -> Option<(f32, f32, f32)> {
        let np = [(p[0] - center[0]) * inv_r, (p[1] - center[1]) * inv_r, (p[2] - center[2]) * inv_r];
        let z = cam_dist - dot3(np, dir);
        if z < 0.15 { return None; }
        let persp = scale / z;
        Some((cx + dot3(np, right) * persp, cy_s - dot3(np, up) * persp, z))
    };

    let mut drew = false;
    if !edges.is_empty() {
        let step = (edges.len() / 16_000).max(1);
        for (ei, &(a, b)) in edges.iter().enumerate().step_by(step) {
            let (Some(sa), Some(sb)) = (project(a), project(b)) else { continue };
            let z_mid = (sa.2 + sb.2) * 0.5;
            let depth_t = (1.0 - ((z_mid - (cam_dist - 1.0)) / 2.0)).clamp(0.25, 1.0);
            let col = if ei % 19 == 0 && depth_t > 0.65 {
                // Subtle signature lime accent on front highlight edges
                [0xC8, 0xFD, 0x04, (depth_t * 235.0) as u8]
            } else {
                [
                    (0x70 as f32 + 0x7A as f32 * depth_t) as u8,
                    (0x82 as f32 + 0x74 as f32 * depth_t) as u8,
                    (0x9A as f32 + 0x5E as f32 * depth_t) as u8,
                    (depth_t * 240.0) as u8,
                ]
            };
            draw_line_aa(fb, w, h, sa.0, sa.1, sb.0, sb.1, col);
            drew = true;
        }
    }

    if !drew && !points.is_empty() {
        let step = (points.len() / 20_000).max(1);
        for &pt in points.iter().step_by(step) {
            let Some((sx, sy, z)) = project(pt) else { continue };
            let dt = (1.0 - ((z - (cam_dist - 1.0)) / 2.0)).clamp(0.3, 1.0);
            let (px, py) = (sx.round() as isize, sy.round() as isize);
            if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                let pi = (py as usize * w + px as usize) * 4;
                fb[pi] = (0x90 as f32 + 0x60 as f32 * dt) as u8;
                fb[pi + 1] = (0xB0 as f32 + 0x45 as f32 * dt) as u8;
                fb[pi + 2] = (0xD0 as f32 + 0x28 as f32 * dt) as u8;
                fb[pi + 3] = 255;
                drew = true;
            }
        }
    }
    drew
}

fn draw_line_aa(fb: &mut [u8], w: usize, h: usize, x0: f32, y0: f32, x1: f32, y1: f32, col: [u8; 4]) {
    let steps = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as i32).clamp(1, 512);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        let (px, py) = (x.round() as isize, y.round() as isize);
        if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
            let idx = (py as usize * w + px as usize) * 4;
            let a = col[3] as u32;
            let dst_a = fb[idx + 3] as u32;
            let out_a = a + (dst_a * (255 - a) + 127) / 255;
            if out_a > 0 {
                for c in 0..3 {
                    fb[idx + c] = ((col[c] as u32 * a + ((fb[idx + c] as u32 * dst_a * (255 - a)) / 255)) / out_a).min(255) as u8;
                }
                fb[idx + 3] = out_a.min(255) as u8;
            }
        }
    }
}

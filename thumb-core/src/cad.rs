//! Lightweight pure-Rust CAD wireframe extractors (STEP, IGES, DXF) for `ufo_neo_thumb.dll`.
//! Zero OpenCASCADE DLLs, zero child processes, strictly bounded entity/edge limits.

use crate::mesh::rasterize_wireframe_iso;
use std::collections::HashMap;

const MAX_POINTS: usize = 80_000;
const MAX_EDGES: usize = 45_000;

pub fn render_cad_thumbnail(bytes: &[u8], ext: &str, vw: usize, vh: usize) -> Option<Vec<u8>> {
    let (edges, points) = match ext {
        "step" | "stp" | "p21" => parse_step_wireframe(bytes),
        "iges" | "igs" => parse_iges_wireframe(bytes),
        "dxf" => parse_dxf_wireframe(bytes),
        _ => {
            if bytes.len() >= 16 && bytes.starts_with(b"ISO-10303-21") {
                parse_step_wireframe(bytes)
            } else {
                return None;
            }
        }
    };
    if edges.is_empty() && points.is_empty() {
        return None;
    }
    let mut fb = vec![0u8; vw * vh * 4];
    if rasterize_wireframe_iso(&edges, &points, &mut fb, vw, vh) {
        Some(fb)
    } else {
        None
    }
}

fn finite3(p: [f32; 3]) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[2].is_finite()
}

/// Extract `#id = CARTESIAN_POINT(...)`, `VERTEX_POINT(..., #pt)`, `EDGE_CURVE(..., #v1, #v2, ...)`,
/// and `POLYLINE` entities directly from ISO-10303-21 ASCII text.
fn parse_step_wireframe(bytes: &[u8]) -> (Vec<([f32; 3], [f32; 3])>, Vec<[f32; 3]>) {
    let text = String::from_utf8_lossy(bytes);
    let mut points: HashMap<u32, [f32; 3]> = HashMap::new();
    let mut vert_to_pt: HashMap<u32, u32> = HashMap::new();
    let mut edge_refs: Vec<(u32, u32)> = Vec::new();
    let mut polyline_refs: Vec<Vec<u32>> = Vec::new();

    for raw in text.split(';') {
        let s = raw.trim();
        let Some(rest) = s.strip_prefix('#') else { continue };
        let Some((id_s, rhs)) = rest.split_once('=') else { continue };
        let Ok(id) = id_s.trim().parse::<u32>() else { continue };
        let rhs = rhs.trim();

        if let Some(args) = rhs.strip_prefix("CARTESIAN_POINT(") {
            if points.len() >= MAX_POINTS {
                continue;
            }
            if let Some(p) = parse_step_triple(args) {
                points.insert(id, p);
            }
        } else if let Some(args) = rhs.strip_prefix("VERTEX_POINT(") {
            if let Some(pid) = extract_step_refs(args).first().copied() {
                vert_to_pt.insert(id, pid);
            }
        } else if let Some(args) = rhs.strip_prefix("EDGE_CURVE(") {
            if edge_refs.len() >= MAX_EDGES {
                continue;
            }
            let refs = extract_step_refs(args);
            if refs.len() >= 2 {
                edge_refs.push((refs[0], refs[1]));
            }
        } else if let Some(args) = rhs.strip_prefix("POLYLINE(") {
            if polyline_refs.len() < 4_000 {
                let refs = extract_step_refs(args);
                if refs.len() >= 2 {
                    polyline_refs.push(refs);
                }
            }
        }
    }

    let mut edges = Vec::with_capacity(edge_refs.len().min(MAX_EDGES));
    for (v1, v2) in edge_refs {
        let p1 = vert_to_pt.get(&v1).and_then(|pid| points.get(pid)).or_else(|| points.get(&v1));
        let p2 = vert_to_pt.get(&v2).and_then(|pid| points.get(pid)).or_else(|| points.get(&v2));
        if let (Some(&a), Some(&b)) = (p1, p2) {
            edges.push((a, b));
            if edges.len() >= MAX_EDGES {
                break;
            }
        }
    }
    if edges.len() < MAX_EDGES {
        for poly in polyline_refs {
            for win in poly.windows(2) {
                if let (Some(&a), Some(&b)) = (points.get(&win[0]), points.get(&win[1])) {
                    edges.push((a, b));
                    if edges.len() >= MAX_EDGES {
                        break;
                    }
                }
            }
        }
    }

    let all_pts: Vec<[f32; 3]> = points.into_values().collect();
    (edges, all_pts)
}

fn parse_step_triple(args: &str) -> Option<[f32; 3]> {
    let inner_start = args.rfind('(')?;
    let inner = &args[inner_start + 1..];
    let inner_end = inner.find(')')?;
    let mut it = inner[..inner_end].split(',').map(str::trim);
    let x = it.next()?.parse::<f32>().ok()?;
    let y = it.next()?.parse::<f32>().ok()?;
    let z = it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let p = [x, y, z];
    if finite3(p) { Some(p) } else { None }
}

fn extract_step_refs(s: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i > start {
                if let Ok(id) = s[start..i].parse::<u32>() {
                    out.push(id);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Extract IGES Type 110 (Line) and Type 116 (Point) from Parameter Data (`P`) section.
fn parse_iges_wireframe(bytes: &[u8]) -> (Vec<([f32; 3], [f32; 3])>, Vec<[f32; 3]>) {
    let text = String::from_utf8_lossy(bytes);
    let mut edges = Vec::new();
    let mut points = Vec::new();
    let mut cur_rec = String::new();
    let mut cur_de = String::new();

    let flush = |rec: &str, edges: &mut Vec<([f32; 3], [f32; 3])>, points: &mut Vec<[f32; 3]>| {
        let mut parts = rec.trim_end_matches(';').split(',').map(str::trim);
        let Some(ty) = parts.next() else { return };
        let parse_f = |s: &str| -> Option<f32> {
            // IGES uses Fortran 'D'/'d' exponents
            s.replace('D', "E").replace('d', "e").parse::<f32>().ok()
        };
        if ty == "110" && edges.len() < MAX_EDGES {
            let vals: Vec<Option<f32>> = parts.take(6).map(parse_f).collect();
            if vals.len() == 6 {
                if let (Some(x1), Some(y1), Some(z1), Some(x2), Some(y2), Some(z2)) =
                    (vals[0], vals[1], vals[2], vals[3], vals[4], vals[5])
                {
                    let (a, b) = ([x1, y1, z1], [x2, y2, z2]);
                    if finite3(a) && finite3(b) {
                        edges.push((a, b));
                    }
                }
            }
        } else if ty == "116" && points.len() < MAX_POINTS {
            let vals: Vec<Option<f32>> = parts.take(3).map(parse_f).collect();
            if vals.len() == 3 {
                if let (Some(x), Some(y), Some(z)) = (vals[0], vals[1], vals[2]) {
                    let p = [x, y, z];
                    if finite3(p) {
                        points.push(p);
                    }
                }
            }
        }
    };

    for line in text.lines() {
        if line.len() < 73 {
            continue;
        }
        let sec = line.as_bytes()[72];
        if sec != b'P' {
            continue;
        }
        let payload = line[..64.min(line.len())].trim_end();
        let de_ptr = line[64..72.min(line.len())].trim();
        if !cur_de.is_empty() && de_ptr != cur_de {
            flush(&cur_rec, &mut edges, &mut points);
            cur_rec.clear();
        }
        cur_de = de_ptr.to_string();
        cur_rec.push_str(payload);
        if payload.ends_with(';') {
            flush(&cur_rec, &mut edges, &mut points);
            cur_rec.clear();
            cur_de.clear();
        }
    }
    if !cur_rec.is_empty() {
        flush(&cur_rec, &mut edges, &mut points);
    }
    (edges, points)
}

/// Extract ASCII DXF `LINE`, `LWPOLYLINE`, `CIRCLE`, and `ARC` entities cleanly.
fn parse_dxf_wireframe(bytes: &[u8]) -> (Vec<([f32; 3], [f32; 3])>, Vec<[f32; 3]>) {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().map(str::trim);
    let mut edges = Vec::new();
    let mut points = Vec::new();

    let mut cur_ent = String::new();
    let mut p1 = [0.0f32; 3];
    let mut p2 = [0.0f32; 3];
    let mut radius = 0.0f32;
    let mut a0 = 0.0f32;
    let mut a1 = 360.0f32;
    let mut lw_pts: Vec<[f32; 3]> = Vec::new();
    let mut lw_x: Option<f32> = None;
    let mut lw_closed = false;

    let flush_ent = |ent: &str,
                     p1: [f32; 3],
                     p2: [f32; 3],
                     r: f32,
                     a0: f32,
                     a1: f32,
                     lw: &mut Vec<[f32; 3]>,
                     closed: bool,
                     edges: &mut Vec<([f32; 3], [f32; 3])>,
                     points: &mut Vec<[f32; 3]>| {
        if edges.len() >= MAX_EDGES {
            lw.clear();
            return;
        }
        match ent {
            "LINE" if finite3(p1) && finite3(p2) => edges.push((p1, p2)),
            "POINT" if finite3(p1) && points.len() < MAX_POINTS => points.push(p1),
            "LWPOLYLINE" if lw.len() >= 2 => {
                for w in lw.windows(2) {
                    edges.push((w[0], w[1]));
                }
                if closed {
                    edges.push((*lw.last().unwrap(), lw[0]));
                }
            }
            "CIRCLE" | "ARC" if r.is_finite() && r > 0.0 && finite3(p1) => {
                let start = if ent == "ARC" { a0.to_radians() } else { 0.0 };
                let mut end = if ent == "ARC" { a1.to_radians() } else { std::f32::consts::TAU };
                if end <= start {
                    end += std::f32::consts::TAU;
                }
                let segs = 24usize;
                for i in 0..segs {
                    let t0 = start + (end - start) * (i as f32 / segs as f32);
                    let t1 = start + (end - start) * ((i + 1) as f32 / segs as f32);
                    edges.push((
                        [p1[0] + r * t0.cos(), p1[1] + r * t0.sin(), p1[2]],
                        [p1[0] + r * t1.cos(), p1[1] + r * t1.sin(), p1[2]],
                    ));
                }
            }
            _ => {}
        }
        lw.clear();
    };

    while let (Some(code), Some(val)) = (lines.next(), lines.next()) {
        if code == "0" {
            flush_ent(&cur_ent, p1, p2, radius, a0, a1, &mut lw_pts, lw_closed, &mut edges, &mut points);
            cur_ent = val.to_ascii_uppercase();
            p1 = [0.0; 3];
            p2 = [0.0; 3];
            radius = 0.0;
            a0 = 0.0;
            a1 = 360.0;
            lw_x = None;
            lw_closed = false;
            continue;
        }
        let fv = val.parse::<f32>().unwrap_or(0.0);
        match code {
            "10" => {
                if cur_ent == "LWPOLYLINE" {
                    lw_x = Some(fv);
                } else {
                    p1[0] = fv;
                }
            }
            "20" => {
                if cur_ent == "LWPOLYLINE" {
                    if let Some(x) = lw_x.take() {
                        if finite3([x, fv, 0.0]) && lw_pts.len() < 4_000 {
                            lw_pts.push([x, fv, 0.0]);
                        }
                    }
                } else {
                    p1[1] = fv;
                }
            }
            "30" => p1[2] = fv,
            "11" => p2[0] = fv,
            "21" => p2[1] = fv,
            "31" => p2[2] = fv,
            "40" => radius = fv,
            "50" => a0 = fv,
            "51" => a1 = fv,
            "70" if cur_ent == "LWPOLYLINE" => {
                lw_closed = (val.parse::<i32>().unwrap_or(0) & 1) != 0;
            }
            _ => {}
        }
    }
    flush_ent(&cur_ent, p1, p2, radius, a0, a1, &mut lw_pts, lw_closed, &mut edges, &mut points);
    (edges, points)
}

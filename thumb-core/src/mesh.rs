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
    pub(crate) fn new(base_color: [f32; 3]) -> Self {
        Self {
            positions: Vec::new(),
            indices: Vec::new(),
            colors: Vec::new(),
            base_color,
        }
    }
}

/// Bounded pure-Rust Binary FBX (v7100-7700) + ASCII FBX extractor with full
/// Objects UID table, Connections hierarchy, Model TRS/Pre/Post/Pivot/Geometric transforms,
/// GlobalSettings Z-up correction, and Material diffuse colors so unopened Explorer thumbnails
/// match UFO-Neo's in-app FBX viewer.
fn parse_fbx_thumb(bytes: &[u8]) -> Option<ThumbMesh> {
    use std::collections::{HashMap, HashSet};

    const MAX_FBX_DEPTH: usize = 32;
    const MAT4_ID: [[f32; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    enum P {
        F(f64),
        I(i64),
        S(String),
        FArr(Vec<f64>),
        IArr(Vec<i32>),
    }
    impl P {
        fn as_i64(&self) -> Option<i64> {
            match *self {
                Self::I(v) => Some(v),
                Self::F(v) if v.is_finite() => Some(v as i64),
                _ => None,
            }
        }
        fn as_f64(&self) -> Option<f64> {
            match *self {
                Self::F(v) if v.is_finite() => Some(v),
                Self::I(v) => Some(v as f64),
                _ => None,
            }
        }
        fn as_str(&self) -> Option<&str> {
            match self {
                Self::S(s) => Some(s.as_str()),
                _ => None,
            }
        }
    }
    struct N {
        name: String,
        props: Vec<P>,
        children: Vec<N>,
    }
    impl N {
        fn child(&self, k: &str) -> Option<&N> {
            self.children.iter().find(|c| c.name == k)
        }
    }

    fn mmul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
        let mut o = [[0.0f32; 4]; 4];
        for c in 0..4 {
            for r in 0..4 {
                o[c][r] = a[0][r] * b[c][0] + a[1][r] * b[c][1] + a[2][r] * b[c][2] + a[3][r] * b[c][3];
            }
        }
        o
    }
    fn mpt(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
        [
            m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
            m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
            m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
        ]
    }
    fn mtr(t: [f64; 3]) -> [[f32; 4]; 4] {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [t[0] as f32, t[1] as f32, t[2] as f32, 1.0],
        ]
    }
    fn msc(s: [f64; 3]) -> [[f32; 4]; 4] {
        [
            [s[0] as f32, 0.0, 0.0, 0.0],
            [0.0, s[1] as f32, 0.0, 0.0],
            [0.0, 0.0, s[2] as f32, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    }
    fn meul(deg: [f64; 3], order: i32) -> [[f32; 4]; 4] {
        let (sx, cx) = (deg[0] as f32).to_radians().sin_cos();
        let (sy, cy) = (deg[1] as f32).to_radians().sin_cos();
        let (sz, cz) = (deg[2] as f32).to_radians().sin_cos();
        let mx = [[1.0, 0.0, 0.0, 0.0], [0.0, cx, sx, 0.0], [0.0, -sx, cx, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let my = [[cy, 0.0, -sy, 0.0], [0.0, 1.0, 0.0, 0.0], [sy, 0.0, cy, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let mz = [[cz, sz, 0.0, 0.0], [-sz, cz, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        match order {
            1 => mmul(my, mmul(mz, mx)),
            2 => mmul(mx, mmul(mz, my)),
            3 => mmul(mz, mmul(mx, my)),
            4 => mmul(my, mmul(mx, mz)),
            5 => mmul(mx, mmul(my, mz)),
            _ => mmul(mz, mmul(my, mx)),
        }
    }
    fn props_map(node: &N) -> HashMap<String, Vec<f64>> {
        let mut map = HashMap::new();
        for pn in node.children.iter().filter(|c| c.name == "Properties70" || c.name == "Properties60") {
            let start = if pn.name == "Properties70" { 4 } else { 3 };
            for p in pn.children.iter().filter(|c| c.name == "P") {
                let Some(k) = p.props.first().and_then(P::as_str) else { continue };
                if start < p.props.len() {
                    let vals: Vec<f64> = p.props[start..].iter().filter_map(P::as_f64).collect();
                    if !vals.is_empty() {
                        map.insert(k.to_string(), vals);
                    }
                }
            }
        }
        map
    }
    fn v3(map: &HashMap<String, Vec<f64>>, k: &str, def: [f64; 3]) -> [f64; 3] {
        match map.get(k) {
            Some(v) if v.len() >= 3 => [v[0], v[1], v[2]],
            _ => def,
        }
    }

    fn parse_bin(bytes: &[u8], cur: &mut usize, limit: usize, is_64: bool, depth: usize) -> Vec<N> {
        let mut out = Vec::new();
        if depth >= MAX_FBX_DEPTH {
            return out;
        }
        let hdr = if is_64 { 25 } else { 13 };
        while *cur + hdr <= limit {
            let (e, np, pl, nl) = if is_64 {
                let e = u64::from_le_bytes([bytes[*cur], bytes[*cur+1], bytes[*cur+2], bytes[*cur+3], bytes[*cur+4], bytes[*cur+5], bytes[*cur+6], bytes[*cur+7]]) as usize;
                let np = u64::from_le_bytes([bytes[*cur+8], bytes[*cur+9], bytes[*cur+10], bytes[*cur+11], bytes[*cur+12], bytes[*cur+13], bytes[*cur+14], bytes[*cur+15]]) as usize;
                let pl = u64::from_le_bytes([bytes[*cur+16], bytes[*cur+17], bytes[*cur+18], bytes[*cur+19], bytes[*cur+20], bytes[*cur+21], bytes[*cur+22], bytes[*cur+23]]) as usize;
                let nl = bytes[*cur+24] as usize;
                *cur += 25;
                (e, np, pl, nl)
            } else {
                let e = u32::from_le_bytes([bytes[*cur], bytes[*cur+1], bytes[*cur+2], bytes[*cur+3]]) as usize;
                let np = u32::from_le_bytes([bytes[*cur+4], bytes[*cur+5], bytes[*cur+6], bytes[*cur+7]]) as usize;
                let pl = u32::from_le_bytes([bytes[*cur+8], bytes[*cur+9], bytes[*cur+10], bytes[*cur+11]]) as usize;
                let nl = bytes[*cur+12] as usize;
                *cur += 13;
                (e, np, pl, nl)
            };
            if e == 0 || *cur + nl > limit || e > limit || e < *cur + nl {
                break;
            }
            let name = String::from_utf8_lossy(&bytes[*cur..*cur + nl]).into_owned();
            *cur += nl;
            let pe = (*cur + pl).min(e);
            let mut props = Vec::with_capacity(np.min(32));
            let mut pc = *cur;
            for _ in 0..np {
                if pc >= pe {
                    break;
                }
                let ty = bytes[pc];
                pc += 1;
                match ty {
                    b'Y' if pc + 2 <= pe => {
                        props.push(P::I(i16::from_le_bytes([bytes[pc], bytes[pc+1]]) as i64));
                        pc += 2;
                    }
                    b'C' if pc + 1 <= pe => {
                        props.push(P::I(bytes[pc] as i64));
                        pc += 1;
                    }
                    b'I' if pc + 4 <= pe => {
                        props.push(P::I(i32::from_le_bytes([bytes[pc], bytes[pc+1], bytes[pc+2], bytes[pc+3]]) as i64));
                        pc += 4;
                    }
                    b'F' if pc + 4 <= pe => {
                        props.push(P::F(f32::from_le_bytes([bytes[pc], bytes[pc+1], bytes[pc+2], bytes[pc+3]]) as f64));
                        pc += 4;
                    }
                    b'D' if pc + 8 <= pe => {
                        props.push(P::F(f64::from_le_bytes([bytes[pc], bytes[pc+1], bytes[pc+2], bytes[pc+3], bytes[pc+4], bytes[pc+5], bytes[pc+6], bytes[pc+7]])));
                        pc += 8;
                    }
                    b'L' if pc + 8 <= pe => {
                        props.push(P::I(i64::from_le_bytes([bytes[pc], bytes[pc+1], bytes[pc+2], bytes[pc+3], bytes[pc+4], bytes[pc+5], bytes[pc+6], bytes[pc+7]])));
                        pc += 8;
                    }
                    b'S' if pc + 4 <= pe => {
                        let sl = u32::from_le_bytes([bytes[pc], bytes[pc+1], bytes[pc+2], bytes[pc+3]]) as usize;
                        pc += 4;
                        if pc + sl > pe { break; }
                        if name == "C" || name == "P" || name == "MappingInformationType" || name == "ReferenceInformationType" {
                            props.push(P::S(String::from_utf8_lossy(&bytes[pc..pc + sl]).into_owned()));
                        } else {
                            props.push(P::S(String::new()));
                        }
                        pc += sl;
                    }
                    b'R' if pc + 4 <= pe => {
                        let sl = u32::from_le_bytes([bytes[pc], bytes[pc+1], bytes[pc+2], bytes[pc+3]]) as usize;
                        pc += 4;
                        if pc + sl > pe { break; }
                        pc += sl;
                    }
                    b'f' | b'd' | b'i' | b'l' | b'b' | b'c' if pc + 12 <= pe => {
                        let len = u32::from_le_bytes([bytes[pc], bytes[pc+1], bytes[pc+2], bytes[pc+3]]) as usize;
                        let enc = u32::from_le_bytes([bytes[pc+4], bytes[pc+5], bytes[pc+6], bytes[pc+7]]);
                        let cl = u32::from_le_bytes([bytes[pc+8], bytes[pc+9], bytes[pc+10], bytes[pc+11]]) as usize;
                        pc += 12;
                        if pc + cl > pe { break; }
                        let slice = &bytes[pc..pc + cl];
                        pc += cl;
                        // Only inflate arrays inside Geometry nodes to stay tiny and fast.
                        if matches!(name.as_str(), "Vertices" | "PolygonVertexIndex" | "Materials") {
                            let raw = if enc == 1 {
                                let mut dec = flate2::read::ZlibDecoder::new(slice).take(MAX_BIN_BYTES as u64);
                                let mut b = Vec::new();
                                if dec.read_to_end(&mut b).is_err() { break; }
                                b
                            } else {
                                if slice.len() > MAX_BIN_BYTES { break; }
                                slice.to_vec()
                            };
                            match ty {
                                b'd' => props.push(P::FArr(raw.chunks_exact(8).take(len.min(MAX_VERTS * 3)).map(|c| f64::from_le_bytes([c[0],c[1],c[2],c[3],c[4],c[5],c[6],c[7]])).collect())),
                                b'f' => props.push(P::FArr(raw.chunks_exact(4).take(len.min(MAX_VERTS * 3)).map(|c| f32::from_le_bytes([c[0],c[1],c[2],c[3]]) as f64).collect())),
                                b'i' => props.push(P::IArr(raw.chunks_exact(4).take(len.min(MAX_TRIS * 4)).map(|c| i32::from_le_bytes([c[0],c[1],c[2],c[3]])).collect())),
                                _ => {}
                            }
                        }
                    }
                    _ => break,
                }
            }
            *cur = pe;
            let want_children = matches!(
                name.as_str(),
                "GlobalSettings" | "Objects" | "Connections" | "Geometry" | "Model" | "Material" | "Properties70" | "Properties60" | "LayerElementMaterial"
            );
            let children = if want_children && *cur + hdr <= e {
                parse_bin(bytes, cur, e, is_64, depth + 1)
            } else {
                Vec::new()
            };
            out.push(N { name, props, children });
            *cur = e;
        }
        out
    }

    fn parse_ascii_block(b: &[u8], i: &mut usize, in_brace: bool, depth: usize) -> Vec<N> {
        let mut out = Vec::new();
        if depth >= MAX_FBX_DEPTH { return out; }
        let skip = |b: &[u8], i: &mut usize| {
            while *i < b.len() {
                match b[*i] {
                    b' ' | b'\t' | b'\r' | b'\n' => *i += 1,
                    b';' => { while *i < b.len() && b[*i] != b'\n' { *i += 1; } }
                    _ => break,
                }
            }
        };
        while *i < b.len() {
            skip(b, i);
            if *i >= b.len() { break; }
            if b[*i] == b'}' { if in_brace { *i += 1; } break; }
            let n0 = *i;
            while *i < b.len() && !matches!(b[*i], b':' | b'{' | b'}' | b'\r' | b'\n' | b' ' | b'\t') { *i += 1; }
            let name = String::from_utf8_lossy(&b[n0..*i]).trim().to_string();
            if name.is_empty() { *i += 1; continue; }
            skip(b, i);
            if *i < b.len() && b[*i] == b':' { *i += 1; }
            let mut props = Vec::new();
            let mut children = Vec::new();
            loop {
                while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b',') { *i += 1; }
                if *i >= b.len() { break; }
                let ch = b[*i];
                if matches!(ch, b'\r' | b'\n' | b';') {
                    skip(b, i);
                    if *i < b.len() && b[*i] == b'{' { *i += 1; children = parse_ascii_block(b, i, true, depth + 1); }
                    break;
                }
                if ch == b'}' { break; }
                if ch == b'{' { *i += 1; children = parse_ascii_block(b, i, true, depth + 1); break; }
                if ch == b'*' {
                    *i += 1;
                    while *i < b.len() && b[*i].is_ascii_digit() { *i += 1; }
                    skip(b, i);
                    if *i < b.len() && b[*i] == b'{' {
                        *i += 1;
                        skip(b, i);
                        if *i + 2 <= b.len() && b[*i] == b'a' && b[*i+1] == b':' { *i += 2; }
                        let a0 = *i;
                        while *i < b.len() && b[*i] != b'}' { *i += 1; }
                        let s = String::from_utf8_lossy(&b[a0..*i]);
                        if *i < b.len() { *i += 1; }
                        if matches!(name.as_str(), "PolygonVertexIndex" | "Materials") {
                            props.push(P::IArr(s.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|t| t.parse::<i32>().ok()).take(MAX_TRIS * 4).collect()));
                        } else if name == "Vertices" {
                            props.push(P::FArr(s.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|t| t.parse::<f64>().ok()).take(MAX_VERTS * 3).collect()));
                        }
                    }
                    break;
                }
                if ch == b'"' {
                    *i += 1;
                    let s0 = *i;
                    while *i < b.len() && b[*i] != b'"' { *i += 1; }
                    props.push(P::S(String::from_utf8_lossy(&b[s0..*i]).into_owned()));
                    if *i < b.len() { *i += 1; }
                } else {
                    let t0 = *i;
                    while *i < b.len() && !matches!(b[*i], b',' | b' ' | b'\t' | b'\r' | b'\n' | b'{' | b'}') { *i += 1; }
                    let tok = String::from_utf8_lossy(&b[t0..*i]);
                    if let Ok(iv) = tok.parse::<i64>() { props.push(P::I(iv)); }
                    else if let Ok(fv) = tok.parse::<f64>() { props.push(P::F(fv)); }
                    else if !tok.is_empty() { props.push(P::S(tok.into_owned())); }
                }
            }
            out.push(N { name, props, children });
        }
        out
    }

    let roots = if bytes.starts_with(b"Kaydara FBX Binary") && bytes.len() >= 27 {
        let ver = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
        let mut cur = 27usize;
        parse_bin(bytes, &mut cur, bytes.len(), ver >= 7500, 0)
    } else {
        let limit = bytes.len().min(MAX_BIN_BYTES);
        let mut i = 0usize;
        parse_ascii_block(&bytes[..limit], &mut i, false, 0)
    };

    let mut root_mat = MAT4_ID;
    if let Some(gs) = roots.iter().find(|n| n.name == "GlobalSettings") {
        let gp = props_map(gs);
        let up_axis = gp.get("UpAxis").and_then(|v| v.first()).copied().unwrap_or(1.0).round() as i32;
        let up_sign = gp.get("UpAxisSign").and_then(|v| v.first()).copied().unwrap_or(1.0).round() as i32;
        if up_axis == 2 {
            root_mat = meul([if up_sign < 0 { 90.0 } else { -90.0 }, 0.0, 0.0], 0);
        }
    }

    struct Geom {
        verts: Vec<[f32; 3]>,
        poly_idx: Vec<i32>,
        mat_ids: Vec<i32>,
        mat_by_poly: bool,
    }
    struct Mod {
        local: [[f32; 4]; 4],
        geom: [[f32; 4]; 4],
        parent: Option<i64>,
    }

    let mut geoms: HashMap<i64, Geom> = HashMap::new();
    let mut geom_order = Vec::new();
    let mut models: HashMap<i64, Mod> = HashMap::new();
    let mut model_order = Vec::new();
    let mut mats: HashMap<i64, [u8; 3]> = HashMap::new();

    if let Some(objs) = roots.iter().find(|n| n.name == "Objects") {
        for obj in &objs.children {
            let uid = obj.props.first().and_then(P::as_i64).unwrap_or(0);
            match obj.name.as_str() {
                "Geometry" => {
                    let Some(vs) = obj.child("Vertices").and_then(|n| match n.props.first()? { P::FArr(v) => Some(v), _ => None }) else { continue };
                    let Some(pi) = obj.child("PolygonVertexIndex").and_then(|n| match n.props.first()? { P::IArr(v) => Some(v), _ => None }) else { continue };
                    let verts: Vec<[f32; 3]> = vs.chunks_exact(3).map(|c| {
                        let p = [c[0] as f32, c[1] as f32, c[2] as f32];
                        if finite3(p) { p } else { [0.0; 3] }
                    }).collect();
                    if verts.len() < 3 || pi.is_empty() { continue; }
                    let mut mat_ids = Vec::new();
                    let mut mat_by_poly = false;
                    if let Some(lm) = obj.child("LayerElementMaterial") {
                        if let Some(P::IArr(a)) = lm.child("Materials").and_then(|n| n.props.first()) {
                            mat_ids = a.clone();
                        }
                        if let Some(s) = lm.child("MappingInformationType").and_then(|n| n.props.first()).and_then(P::as_str) {
                            mat_by_poly = s == "ByPolygon";
                        }
                    }
                    geoms.insert(uid, Geom { verts, poly_idx: pi.clone(), mat_ids, mat_by_poly });
                    geom_order.push(uid);
                }
                "Model" => {
                    let pm = props_map(obj);
                    let t = v3(&pm, "Lcl Translation", [0.0; 3]);
                    let r = v3(&pm, "Lcl Rotation", [0.0; 3]);
                    let s = v3(&pm, "Lcl Scaling", [1.0; 3]);
                    let pre_r = v3(&pm, "PreRotation", [0.0; 3]);
                    let post_r = v3(&pm, "PostRotation", [0.0; 3]);
                    let r_ord = pm.get("RotationOrder").and_then(|v| v.first()).copied().unwrap_or(0.0).round() as i32;
                    let r_off = v3(&pm, "RotationOffset", [0.0; 3]);
                    let r_piv = v3(&pm, "RotationPivot", [0.0; 3]);
                    let s_off = v3(&pm, "ScalingOffset", [0.0; 3]);
                    let s_piv = v3(&pm, "ScalingPivot", [0.0; 3]);
                    let gt = v3(&pm, "GeometricTranslation", [0.0; 3]);
                    let gr = v3(&pm, "GeometricRotation", [0.0; 3]);
                    let gs = v3(&pm, "GeometricScaling", [1.0; 3]);
                    let local = mmul(mtr(t), mmul(mtr(r_off), mmul(mtr(r_piv), mmul(meul(pre_r, 0), mmul(meul(r, r_ord), mmul(meul(post_r, 0), mmul(mtr([-r_piv[0], -r_piv[1], -r_piv[2]]), mmul(mtr(s_off), mmul(mtr(s_piv), mmul(msc(s), mtr([-s_piv[0], -s_piv[1], -s_piv[2]])))))))))));
                    let geom = mmul(mtr(gt), mmul(meul(gr, 0), msc(gs)));
                    models.insert(uid, Mod { local, geom, parent: None });
                    model_order.push(uid);
                }
                "Material" => {
                    let pm = props_map(obj);
                    let dc = pm.get("Maya|baseColor")
                        .or_else(|| pm.get("BaseColor"))
                        .or_else(|| pm.get("DiffuseColor"))
                        .or_else(|| pm.get("Diffuse"))
                        .filter(|v| v.len() >= 3)
                        .map(|v| [v[0], v[1], v[2]])
                        .unwrap_or([0.82, 0.84, 0.88]);
                    let df = pm.get("DiffuseFactor").and_then(|v| v.first()).copied().unwrap_or(1.0);
                    mats.insert(uid, [
                        ((dc[0] * df).clamp(0.0, 1.0) * 255.0).round() as u8,
                        ((dc[1] * df).clamp(0.0, 1.0) * 255.0).round() as u8,
                        ((dc[2] * df).clamp(0.0, 1.0) * 255.0).round() as u8,
                    ]);
                }
                _ => {}
            }
        }
    }

    let mut model_geoms: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut model_mats: HashMap<i64, Vec<[u8; 3]>> = HashMap::new();
    if let Some(conns) = roots.iter().find(|n| n.name == "Connections") {
        for c in conns.children.iter().filter(|c| c.name == "C") {
            let (Some(src), Some(dst)) = (c.props.get(1).and_then(P::as_i64), c.props.get(2).and_then(P::as_i64)) else { continue };
            if models.contains_key(&src) && models.contains_key(&dst) && src != dst {
                if let Some(m) = models.get_mut(&src) { m.parent = Some(dst); }
            } else if geoms.contains_key(&src) && models.contains_key(&dst) {
                model_geoms.entry(dst).or_default().push(src);
            } else if let Some(&col) = mats.get(&src) {
                if models.contains_key(&dst) {
                    model_mats.entry(dst).or_default().push(col);
                }
            }
        }
    }

    fn world_mat(uid: i64, models: &HashMap<i64, Mod>, root_mat: [[f32; 4]; 4], cache: &mut HashMap<i64, [[f32; 4]; 4]>, visiting: &mut HashSet<i64>) -> [[f32; 4]; 4] {
        if let Some(&m) = cache.get(&uid) { return m; }
        let Some(md) = models.get(&uid) else { return root_mat };
        if !visiting.insert(uid) { return mmul(root_mat, md.local); }
        let pm = md.parent.map(|p| world_mat(p, models, root_mat, cache, visiting)).unwrap_or(root_mat);
        visiting.remove(&uid);
        let w = mmul(pm, md.local);
        cache.insert(uid, w);
        w
    }

    let mut mesh = ThumbMesh::new([0.82, 0.84, 0.88]);
    let mut wm_cache = HashMap::new();
    let mut visiting = HashSet::new();
    let mut used_geoms = HashSet::new();

    let emit_geom = |mesh: &mut ThumbMesh, g: &Geom, xform: [[f32; 4]; 4], slots: &[[u8; 3]]| {
        if mesh.positions.len() >= MAX_VERTS || mesh.indices.len() >= MAX_TRIS * 3 { return; }
        let mut poly: Vec<usize> = Vec::new();
        let mut poly_i = 0usize;
        for &raw_i in &g.poly_idx {
            let end_poly = raw_i < 0;
            let vi = if end_poly { (!raw_i) as usize } else { raw_i as usize };
            if vi < g.verts.len() { poly.push(vi); }
            if end_poly {
                if poly.len() >= 3 && mesh.positions.len() + poly.len() <= MAX_VERTS && mesh.indices.len() + (poly.len() - 2) * 3 <= MAX_TRIS * 3 {
                    let slot = if g.mat_ids.is_empty() { 0 } else if g.mat_by_poly { g.mat_ids.get(poly_i).copied().unwrap_or(0).max(0) as usize } else { g.mat_ids[0].max(0) as usize };
                    let col = slots.get(slot).or_else(|| slots.first()).copied().unwrap_or([209, 214, 224]);
                    let base = mesh.positions.len() as u32;
                    for &v in &poly {
                        let p = mpt(&xform, g.verts[v]);
                        mesh.positions.push(if finite3(p) { p } else { [0.0; 3] });
                        mesh.colors.push(col);
                    }
                    for k in 1..(poly.len() - 1) {
                        mesh.indices.push(base);
                        mesh.indices.push(base + k as u32);
                        mesh.indices.push(base + k as u32 + 1);
                    }
                }
                poly.clear();
                poly_i += 1;
            }
        }
    };

    for &muid in &model_order {
        let Some(gs) = model_geoms.get(&muid) else { continue };
        let Some(md) = models.get(&muid) else { continue };
        let wm = mmul(world_mat(muid, &models, root_mat, &mut wm_cache, &mut visiting), md.geom);
        let slots = model_mats.get(&muid).map(|v| v.as_slice()).unwrap_or(&[]);
        for &guid in gs {
            if let Some(g) = geoms.get(&guid) {
                used_geoms.insert(guid);
                emit_geom(&mut mesh, g, wm, slots);
            }
        }
    }
    for guid in geom_order {
        if !used_geoms.contains(&guid) {
            if let Some(g) = geoms.get(&guid) {
                emit_geom(&mut mesh, g, root_mat, &[]);
            }
        }
    }

    if mesh.indices.is_empty() { None } else { Some(mesh) }
}

/// Bounded pure-Rust Collada (.dae) mesh preview extractor.
fn parse_dae_thumb(bytes: &[u8]) -> Option<ThumbMesh> {
    if bytes.len() as u64 > MAX_XML_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut reader = quick_xml::Reader::from_str(text);
    let mut buf = Vec::new();
    let mut in_pos_array = false;
    let mut in_p = false;
    let mut in_triangles = false;
    let mut tri_stride = 1usize;
    let mut mesh = ThumbMesh::new([0.80, 0.85, 0.90]);
    let mut cur_floats: Vec<f32> = Vec::new();
    let mut base_v = 0u32;
    let mut nv = 0usize;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                let ln = e.local_name();
                if ln.as_ref() == b"float_array" {
                    let mut is_pos = false;
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"id" {
                            let val = String::from_utf8_lossy(&a.value).to_ascii_lowercase();
                            if val.contains("position") {
                                is_pos = true;
                            }
                        }
                    }
                    if is_pos {
                        in_pos_array = true;
                        cur_floats.clear();
                    }
                } else if ln.as_ref() == b"triangles" || ln.as_ref() == b"polylist" {
                    in_triangles = true;
                    tri_stride = 1;
                } else if in_triangles && ln.as_ref() == b"input" {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"offset" {
                            if let Ok(off) = String::from_utf8_lossy(&a.value).parse::<usize>() {
                                tri_stride = tri_stride.max(off + 1);
                            }
                        }
                    }
                } else if in_triangles && ln.as_ref() == b"p" {
                    in_p = true;
                }
            }
            Ok(quick_xml::events::Event::Text(t)) => {
                if in_pos_array {
                    if let Ok(s) = std::str::from_utf8(t.as_ref()) {
                        for tok in s.split_whitespace() {
                            if let Ok(v) = tok.parse::<f32>() {
                                cur_floats.push(v);
                            }
                            if cur_floats.len() >= MAX_VERTS * 3 {
                                break;
                            }
                        }
                    }
                } else if in_p && nv >= 3 {
                    if let Ok(s) = std::str::from_utf8(t.as_ref()) {
                        let vals: Vec<usize> = s.split_whitespace().filter_map(|w| w.parse::<usize>().ok()).take(MAX_TRIS * 3 * tri_stride.max(1)).collect();
                        let v_idxs: Vec<u32> = vals.chunks(tri_stride.max(1)).filter_map(|c| {
                            let vi = c[0];
                            if vi < nv { Some(base_v + vi as u32) } else { None }
                        }).collect();
                        for tri in v_idxs.chunks_exact(3) {
                            if mesh.indices.len() + 3 > MAX_TRIS * 3 {
                                break;
                            }
                            mesh.indices.push(tri[0]);
                            mesh.indices.push(tri[1]);
                            mesh.indices.push(tri[2]);
                        }
                    }
                }
            }
            Ok(quick_xml::events::Event::End(e)) => {
                let ln = e.local_name();
                if ln.as_ref() == b"float_array" && in_pos_array {
                    in_pos_array = false;
                    base_v = mesh.positions.len() as u32;
                    nv = (cur_floats.len() / 3).min(MAX_VERTS.saturating_sub(mesh.positions.len()));
                    for c in cur_floats.chunks_exact(3).take(nv) {
                        let p = [c[0], c[1], c[2]];
                        mesh.positions.push(if finite3(p) { p } else { [0.0; 3] });
                    }
                } else if ln.as_ref() == b"p" {
                    in_p = false;
                } else if ln.as_ref() == b"triangles" || ln.as_ref() == b"polylist" {
                    in_triangles = false;
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    if mesh.indices.is_empty() { None } else { Some(mesh) }
}

pub fn render_mesh_thumbnail(bytes: &[u8], ext: &str, vw: usize, vh: usize) -> Option<Vec<u8>> {
    let mesh = match ext {
        "stl" => parse_stl(bytes),
        "obj" => parse_obj(bytes),
        "ply" => parse_ply(bytes),
        "off" => parse_off(bytes),
        "3mf" => parse_3mf(bytes),
        "fbx" => parse_fbx_thumb(bytes),
        "dae" => parse_dae_thumb(bytes),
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

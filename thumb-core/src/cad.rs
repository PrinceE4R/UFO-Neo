//! Pure-Rust CAD surface & wireframe extractors (STEP, IGES, DXF) for `ufo_thumb_3d.dll`.
//! Zero OpenCASCADE DLLs, zero child processes, zero filesystem I/O, strictly bounded limits.
//!
//! The STEP path mirrors UFO-Neo's in-app Surface-Based B-Rep engine (`src/viewers/cad_decode.rs`)
//! so Explorer thumbnails match the in-app `METADATA & OPTIONS` preview even before a file is
//! opened in UFO-Neo.

use crate::mesh::{rasterize_mesh_iso, rasterize_wireframe_iso, ThumbMesh};
use std::collections::{HashMap, HashSet};

const MAX_POINTS: usize = 80_000;
const MAX_EDGES: usize = 45_000;
const MAX_STEP_ENTITIES: usize = 120_000;
const MAX_STEP_TRIS: usize = 90_000;
const MAX_DELAUNAY_PTS: usize = 360;

pub fn render_cad_thumbnail(bytes: &[u8], ext: &str, vw: usize, vh: usize) -> Option<Vec<u8>> {
    let is_step = matches!(ext, "step" | "stp" | "p21")
        || (bytes.len() >= 16 && bytes.starts_with(b"ISO-10303-21"));

    // Render STEP models as shaded solid B-Rep meshes (matching in-app Surface-Based previews),
    // falling back to wireframe only for pure wireframe-only STEP files with zero faces.
    if is_step {
        if let Some(mesh) = parse_step_solid_mesh(bytes) {
            let mut fb = vec![0u8; vw * vh * 4];
            if rasterize_mesh_iso(&mesh, &mut fb, vw, vh) {
                return Some(fb);
            }
        }
    }

    let (edges, points) = match ext {
        "step" | "stp" | "p21" => parse_step_wireframe(bytes),
        "iges" | "igs" => parse_iges_wireframe(bytes),
        "dxf" => parse_dxf_wireframe(bytes),
        _ => {
            if is_step {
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

// ============================================================================
// BOUNDED PURE-RUST STEP (ISO-10303-21) SURFACE-BASED B-REP TESSELLATOR
// ============================================================================

#[derive(Clone, Debug)]
struct StepEntity {
    name: String,
    args: Vec<String>,
}

fn parse_step_solid_mesh(bytes: &[u8]) -> Option<ThumbMesh> {
    let text = String::from_utf8_lossy(bytes);
    let entities = parse_step_entities(&text);
    if entities.is_empty() {
        return None;
    }

    let item_colors = extract_step_colors(&entities);
    let mut mesh = ThumbMesh::new([186.0 / 255.0, 198.0 / 255.0, 212.0 / 255.0]);

    for (&fid, ent) in &entities {
        if mesh.indices.len() / 3 >= MAX_STEP_TRIS {
            break;
        }
        if ent.name != "ADVANCED_FACE" && ent.name != "FACE_SURFACE" {
            continue;
        }
        if ent.args.len() < 4 {
            continue;
        }
        let bound_ids = parse_ref_list(&ent.args[1]);
        let surf_id = parse_ref(&ent.args[2]);
        let same_sense = ent.args[3].trim() != ".F.";

        let face_rgb = item_colors
            .get(&fid)
            .or_else(|| surf_id.and_then(|sid| item_colors.get(&sid)))
            .copied()
            .unwrap_or([186, 198, 212]);

        let mut outer_loop: Vec<[f32; 3]> = Vec::new();
        let mut inner_loops: Vec<Vec<[f32; 3]>> = Vec::new();

        for bid in bound_ids {
            if let Some(bent) = entities.get(&bid) {
                if bent.args.len() < 3 {
                    continue;
                }
                let is_outer = bent.name == "FACE_OUTER_BOUND";
                let Some(loop_id) = parse_ref(&bent.args[1]) else {
                    continue;
                };
                let bound_orient = bent.args[2].trim() != ".F.";
                let poly = discretize_step_loop(&entities, loop_id, bound_orient);
                if poly.len() >= 3 {
                    if is_outer && outer_loop.is_empty() {
                        outer_loop = poly;
                    } else {
                        inner_loops.push(poly);
                    }
                }
            }
        }

        if outer_loop.is_empty() && !inner_loops.is_empty() {
            outer_loop = inner_loops.remove(0);
        }

        let mut tessellated = false;
        if let Some(sid) = surf_id {
            if let Some(sent) = entities.get(&sid) {
                match sent.name.as_str() {
                    "PLANE" => {
                        if let Some((origin, ax_x, ax_y, mut ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            if !same_sense {
                                ax_z = neg3(ax_z);
                            }
                            if outer_loop.len() >= 3 {
                                let _ = ax_z;
                                tessellate_planar_face_with_holes(
                                    &outer_loop,
                                    &inner_loops,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    face_rgb,
                                    &mut mesh,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "CYLINDRICAL_SURFACE" => {
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let radius = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            if radius.is_finite() && radius > 1e-6 && !outer_loop.is_empty() {
                                tessellate_cylinder_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    radius,
                                    same_sense,
                                    face_rgb,
                                    &mut mesh,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "CONICAL_SURFACE" => {
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let radius = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            let semi_angle =
                                sent.args.get(3).and_then(|s| parse_f32(s)).unwrap_or(0.25);
                            if radius.is_finite() && semi_angle.is_finite() && !outer_loop.is_empty()
                            {
                                tessellate_cone_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    radius,
                                    semi_angle,
                                    same_sense,
                                    face_rgb,
                                    &mut mesh,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "SPHERICAL_SURFACE" => {
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let radius = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            if radius.is_finite() && radius > 1e-6 {
                                tessellate_sphere_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    radius,
                                    same_sense,
                                    face_rgb,
                                    &mut mesh,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "TOROIDAL_SURFACE" => {
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let major_r = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(2.0);
                            let minor_r = sent.args.get(3).and_then(|s| parse_f32(s)).unwrap_or(0.5);
                            if major_r.is_finite()
                                && minor_r.is_finite()
                                && major_r > 1e-6
                                && minor_r > 1e-6
                            {
                                tessellate_torus_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    major_r,
                                    minor_r,
                                    same_sense,
                                    face_rgb,
                                    &mut mesh,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "B_SPLINE_SURFACE_WITH_KNOTS"
                    | "B_SPLINE_SURFACE"
                    | "BEZIER_SURFACE"
                    | "QUASI_UNIFORM_SURFACE"
                    | "UNIFORM_SURFACE" => {
                        if tessellate_bspline_surface(
                            &entities,
                            sent,
                            &outer_loop,
                            &inner_loops,
                            same_sense,
                            face_rgb,
                            &mut mesh,
                        ) {
                            tessellated = true;
                        }
                    }
                    "SURFACE_OF_LINEAR_EXTRUSION" => {
                        if tessellate_step_extrusion_surface(
                            &entities,
                            sent,
                            &outer_loop,
                            same_sense,
                            face_rgb,
                            &mut mesh,
                        ) {
                            tessellated = true;
                        }
                    }
                    "SURFACE_OF_REVOLUTION" => {
                        if tessellate_step_revolution_surface(
                            &entities,
                            sent,
                            &outer_loop,
                            same_sense,
                            face_rgb,
                            &mut mesh,
                        ) {
                            tessellated = true;
                        }
                    }
                    _ => {}
                }
            }
        }

        if !tessellated && outer_loop.len() >= 3 {
            let (origin, ax_x, ax_y, _) = compute_best_fit_plane(&outer_loop);
            tessellate_planar_face_with_holes(
                &outer_loop,
                &inner_loops,
                origin,
                ax_x,
                ax_y,
                face_rgb,
                &mut mesh,
            );
        }
    }

    if mesh.indices.len() < 3 {
        return None;
    }

    // Match UFO-Neo's in-app CAD Z-up -> viewport Y-up orientation ([x, y, z] -> [x, z, -y]).
    for p in &mut mesh.positions {
        let (x, y, z) = (p[0], p[1], p[2]);
        *p = [x, z, -y];
    }

    Some(mesh)
}

fn parse_step_entities(text: &str) -> HashMap<u32, StepEntity> {
    let mut map = HashMap::new();
    let body = text.find("DATA;").map(|i| &text[i + 5..]).unwrap_or(text);

    let bytes = body.as_bytes();
    let mut stmt = String::with_capacity(256);
    let mut i = 0;
    let n = bytes.len();
    let mut in_str = false;
    while i < n {
        let b = bytes[i];
        if !in_str && b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if b == b'\'' {
            in_str = !in_str;
            stmt.push('\'');
            i += 1;
            continue;
        }
        if !in_str && b == b';' {
            if map.len() >= MAX_STEP_ENTITIES {
                break;
            }
            let trimmed = stmt.trim();
            if let Some(rest) = trimmed.strip_prefix('#') {
                if let Some(eq_idx) = rest.find('=') {
                    if let Ok(id) = rest[..eq_idx].trim().parse::<u32>() {
                        let rhs = rest[eq_idx + 1..].trim();
                        if let Some((name, args)) = parse_step_rhs(rhs) {
                            map.insert(id, StepEntity { name, args });
                        }
                    }
                }
            }
            stmt.clear();
            i += 1;
            continue;
        }
        if stmt.len() < 131_072 {
            if b == b'\r' || b == b'\n' {
                stmt.push(' ');
            } else {
                stmt.push(b as char);
            }
        }
        i += 1;
    }
    map
}

fn extract_compound_clause(inner: &str, key: &str) -> Option<Vec<String>> {
    let bytes = inner.as_bytes();
    let klen = key.len();
    let mut start = 0usize;
    while let Some(rel) = inner[start..].find(key) {
        let pos = start + rel;
        let prev_ok =
            pos == 0 || (!bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_');
        let after = pos + klen;
        let rest = inner[after..].trim_start();
        if prev_ok && rest.starts_with('(') {
            let open_rel = inner[after..].find('(')?;
            let open = after + open_rel;
            let close = find_matching_paren(inner, open)?;
            return Some(split_step_args(&inner[open + 1..close]));
        }
        start = pos + klen;
    }
    None
}

fn parse_step_rhs(rhs: &str) -> Option<(String, Vec<String>)> {
    if rhs.starts_with('(') && rhs.ends_with(')') {
        let inner = &rhs[1..rhs.len() - 1];
        if let Some(mut base_args) = extract_compound_clause(inner, "B_SPLINE_SURFACE") {
            if let Some(knot_args) = extract_compound_clause(inner, "B_SPLINE_SURFACE_WITH_KNOTS") {
                base_args.extend(knot_args);
            }
            if let Some(rat_args) = extract_compound_clause(inner, "RATIONAL_B_SPLINE_SURFACE") {
                for ra in rat_args {
                    base_args.push(format!("WEIGHTS:{}", ra));
                }
            }
            return Some(("B_SPLINE_SURFACE_WITH_KNOTS".to_string(), base_args));
        }
        if let Some(args) = extract_compound_clause(inner, "B_SPLINE_SURFACE_WITH_KNOTS") {
            return Some(("B_SPLINE_SURFACE_WITH_KNOTS".to_string(), args));
        }
        if let Some(mut base_args) = extract_compound_clause(inner, "B_SPLINE_CURVE") {
            if let Some(knot_args) = extract_compound_clause(inner, "B_SPLINE_CURVE_WITH_KNOTS") {
                base_args.extend(knot_args);
            }
            if let Some(rat_args) = extract_compound_clause(inner, "RATIONAL_B_SPLINE_CURVE") {
                for ra in rat_args {
                    base_args.push(format!("WEIGHTS:{}", ra));
                }
            }
            return Some(("B_SPLINE_CURVE_WITH_KNOTS".to_string(), base_args));
        }
        if let Some(args) = extract_compound_clause(inner, "B_SPLINE_CURVE_WITH_KNOTS") {
            return Some(("B_SPLINE_CURVE_WITH_KNOTS".to_string(), args));
        }
        return None;
    }
    let open = rhs.find('(')?;
    let close = find_matching_paren(rhs, open)?;
    let name = rhs[..open].trim().to_ascii_uppercase();
    let args = split_step_args(&rhs[open + 1..close]);
    Some((name, args))
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut in_str = false;
    for (i, &b) in bytes.iter().enumerate().skip(open_idx) {
        if b == b'\'' {
            in_str = !in_str;
        } else if !in_str {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
    }
    None
}

fn split_step_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut in_str = false;
    for ch in s.chars() {
        if ch == '\'' {
            in_str = !in_str;
            cur.push(ch);
        } else if !in_str {
            match ch {
                '(' => {
                    depth += 1;
                    cur.push(ch);
                }
                ')' => {
                    depth -= 1;
                    cur.push(ch);
                }
                ',' if depth == 0 => {
                    out.push(cur.trim().to_string());
                    cur.clear();
                }
                _ => cur.push(ch),
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn unquote_step(s: &str) -> String {
    let t = s.trim();
    if t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2 {
        t[1..t.len() - 1].replace("''", "'")
    } else {
        t.to_string()
    }
}

fn parse_ref(s: &str) -> Option<u32> {
    s.trim().strip_prefix('#')?.trim().parse::<u32>().ok()
}

fn parse_ref_list(s: &str) -> Vec<u32> {
    let t = s.trim();
    let inner = t
        .strip_prefix('(')
        .and_then(|x| x.strip_suffix(')'))
        .unwrap_or(t);
    inner.split(',').filter_map(parse_ref).collect()
}

fn parse_f32(s: &str) -> Option<f32> {
    let v = s.trim().replace('D', "E").replace('d', "e").parse::<f32>().ok()?;
    if v.is_finite() { Some(v) } else { None }
}

fn parse_f32_tuple3(s: &str) -> Option<[f32; 3]> {
    let t = s.trim();
    let inner = t.strip_prefix('(')?.strip_suffix(')')?;
    let mut it = inner.split(',');
    let x = parse_f32(it.next()?)?;
    let y = parse_f32(it.next()?)?;
    let z = it.next().and_then(parse_f32).unwrap_or(0.0);
    let p = [x, y, z];
    if finite3(p) { Some(p) } else { None }
}

fn parse_f32_list(s: &str) -> Vec<f32> {
    let t = s.trim().trim_start_matches('(').trim_end_matches(')');
    t.split(',').filter_map(parse_f32).collect()
}

fn parse_usize_list(s: &str) -> Vec<usize> {
    let t = s.trim().trim_start_matches('(').trim_end_matches(')');
    t.split(',').filter_map(|tok| tok.trim().parse::<usize>().ok()).collect()
}

fn step_point(entities: &HashMap<u32, StepEntity>, id: u32) -> Option<[f32; 3]> {
    let ent = entities.get(&id)?;
    match ent.name.as_str() {
        "CARTESIAN_POINT" => parse_f32_tuple3(ent.args.get(1)?),
        "VERTEX_POINT" => {
            let pid = parse_ref(ent.args.get(1)?)?;
            step_point(entities, pid)
        }
        _ => None,
    }
}

fn step_dir(entities: &HashMap<u32, StepEntity>, id: u32) -> Option<[f32; 3]> {
    let ent = entities.get(&id)?;
    if ent.name == "DIRECTION" {
        return parse_f32_tuple3(ent.args.get(1)?).map(normalize3);
    }
    None
}

fn parse_step_axis2(
    entities: &HashMap<u32, StepEntity>,
    id: u32,
) -> Option<([f32; 3], [f32; 3], [f32; 3], [f32; 3])> {
    let ent = entities.get(&id)?;
    if ent.name != "AXIS2_PLACEMENT_3D" {
        return None;
    }
    let origin = parse_ref(ent.args.get(1)?).and_then(|p| step_point(entities, p))?;
    let ax_z = ent
        .args
        .get(2)
        .and_then(|s| parse_ref(s))
        .and_then(|d| step_dir(entities, d))
        .unwrap_or([0.0, 0.0, 1.0]);
    let ref_x = ent
        .args
        .get(3)
        .and_then(|s| parse_ref(s))
        .and_then(|d| step_dir(entities, d));
    let (ax_x, ax_y) = build_orthonormal_basis(ax_z, ref_x);
    Some((origin, ax_x, ax_y, ax_z))
}

fn parse_step_axis2_from_surface(
    entities: &HashMap<u32, StepEntity>,
    sent: &StepEntity,
) -> Option<([f32; 3], [f32; 3], [f32; 3], [f32; 3])> {
    let aid = parse_ref(sent.args.get(1)?)?;
    parse_step_axis2(entities, aid)
}

/// Extract AP214/AP242 per-face / per-solid RGB colors (`COLOUR_RGB`, `DRAUGHTING_PRE_DEFINED_COLOUR`,
/// `SURFACE_SIDE_STYLE`, `STYLED_ITEM`, `OVER_RIDING_STYLED_ITEM`), propagating solid/shell styles
/// down to faces while preserving explicit face-level overrides.
fn extract_step_colors(entities: &HashMap<u32, StepEntity>) -> HashMap<u32, [u8; 3]> {
    let mut raw_rgb: HashMap<u32, [u8; 3]> = HashMap::new();
    for (&id, ent) in entities {
        match ent.name.as_str() {
            "COLOUR_RGB" if ent.args.len() >= 4 => {
                if let (Some(r), Some(g), Some(b)) = (
                    parse_f32(&ent.args[1]),
                    parse_f32(&ent.args[2]),
                    parse_f32(&ent.args[3]),
                ) {
                    raw_rgb.insert(
                        id,
                        [
                            (r.clamp(0.0, 1.0) * 255.0) as u8,
                            (g.clamp(0.0, 1.0) * 255.0) as u8,
                            (b.clamp(0.0, 1.0) * 255.0) as u8,
                        ],
                    );
                }
            }
            "DRAUGHTING_PRE_DEFINED_COLOUR" if !ent.args.is_empty() => {
                let cname = unquote_step(&ent.args[0]).to_ascii_lowercase();
                let rgb = match cname.as_str() {
                    "red" => [220, 48, 48],
                    "green" => [48, 200, 72],
                    "blue" => [52, 120, 235],
                    "yellow" => [238, 210, 48],
                    "cyan" => [48, 215, 225],
                    "magenta" => [215, 64, 210],
                    "white" => [235, 238, 242],
                    "black" => [32, 34, 38],
                    _ => [186, 194, 206],
                };
                raw_rgb.insert(id, rgb);
            }
            _ => {}
        }
    }

    let mut style_rgb: HashMap<u32, [u8; 3]> = HashMap::new();
    for (&id, ent) in entities {
        if ent.name == "SURFACE_SIDE_STYLE" && ent.args.len() >= 2 {
            let mut stack = parse_ref_list(&ent.args[1]);
            let mut visited = 0usize;
            while let Some(cur) = stack.pop() {
                if visited > 64 {
                    break;
                }
                visited += 1;
                if let Some(&rgb) = raw_rgb.get(&cur) {
                    style_rgb.insert(id, rgb);
                    break;
                }
                if let Some(ce) = entities.get(&cur) {
                    for arg in &ce.args {
                        stack.extend(parse_ref_list(arg));
                    }
                }
            }
        }
    }

    let mut colors: HashMap<u32, [u8; 3]> = HashMap::new();
    for ent in entities.values() {
        if (ent.name == "STYLED_ITEM" || ent.name == "OVER_RIDING_STYLED_ITEM")
            && ent.args.len() >= 3
        {
            let Some(target_id) = parse_ref(&ent.args[2]) else {
                continue;
            };
            let mut stack = parse_ref_list(&ent.args[1]);
            let mut visited = 0usize;
            while let Some(cur) = stack.pop() {
                if visited > 64 {
                    break;
                }
                visited += 1;
                if let Some(&rgb) = style_rgb.get(&cur) {
                    colors.insert(target_id, rgb);
                    break;
                }
                if let Some(ce) = entities.get(&cur) {
                    for arg in &ce.args {
                        stack.extend(parse_ref_list(arg));
                    }
                }
            }
        }
    }

    let mut face_parent_colors: HashMap<u32, [u8; 3]> = HashMap::new();
    for (&parent_id, &parent_rgb) in &colors {
        let Some(pent) = entities.get(&parent_id) else {
            continue;
        };
        if matches!(
            pent.name.as_str(),
            "MANIFOLD_SOLID_BREP"
                | "BREP_WITH_VOIDS"
                | "FACETED_BREP"
                | "CLOSED_SHELL"
                | "OPEN_SHELL"
                | "SHELL_BASED_SURFACE_MODEL"
                | "MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                | "ADVANCED_BREP_SHAPE_REPRESENTATION"
                | "GEOMETRIC_SET"
        ) {
            let mut stack: Vec<u32> = Vec::new();
            for arg in &pent.args {
                stack.extend(parse_ref_list(arg));
            }
            let mut seen = HashSet::new();
            while let Some(cid) = stack.pop() {
                if !seen.insert(cid) || seen.len() > 20_000 {
                    continue;
                }
                if let Some(cent) = entities.get(&cid) {
                    if cent.name == "ADVANCED_FACE" || cent.name == "FACE_SURFACE" {
                        face_parent_colors.entry(cid).or_insert(parent_rgb);
                    } else if matches!(
                        cent.name.as_str(),
                        "CLOSED_SHELL"
                            | "OPEN_SHELL"
                            | "ORIENTED_CLOSED_SHELL"
                            | "MANIFOLD_SOLID_BREP"
                            | "BREP_WITH_VOIDS"
                    ) {
                        for arg in &cent.args {
                            stack.extend(parse_ref_list(arg));
                        }
                    }
                }
            }
        }
    }
    for (fid, rgb) in face_parent_colors {
        colors.entry(fid).or_insert(rgb);
    }

    colors
}

fn discretize_step_loop(
    entities: &HashMap<u32, StepEntity>,
    loop_id: u32,
    bound_orient: bool,
) -> Vec<[f32; 3]> {
    let Some(lent) = entities.get(&loop_id) else {
        return Vec::new();
    };
    if lent.name == "POLY_LOOP" {
        let pids = parse_ref_list(lent.args.get(1).map(|s| s.as_str()).unwrap_or(""));
        let mut pts: Vec<[f32; 3]> = pids
            .into_iter()
            .take(1024)
            .filter_map(|id| step_point(entities, id))
            .collect();
        if !bound_orient {
            pts.reverse();
        }
        return pts;
    }
    if lent.name != "EDGE_LOOP" || lent.args.len() < 2 {
        return Vec::new();
    }

    let oe_ids = parse_ref_list(&lent.args[1]);
    let mut loop_pts: Vec<[f32; 3]> = Vec::new();
    for oe_id in oe_ids.into_iter().take(512) {
        let Some(oe) = entities
            .get(&oe_id)
            .filter(|e| e.name == "ORIENTED_EDGE" && e.args.len() >= 5)
        else {
            continue;
        };
        let Some(ec_id) = parse_ref(&oe.args[3]) else {
            continue;
        };
        let oe_orient = oe.args[4].trim() != ".F.";
        let pts = discretize_step_edge_curve(entities, ec_id, oe_orient);
        if pts.len() >= 2 {
            for (idx, pt) in pts.into_iter().enumerate() {
                if idx == 0 && !loop_pts.is_empty() {
                    if len3(sub3(*loop_pts.last().unwrap(), pt)) < 1e-4 {
                        continue;
                    }
                }
                loop_pts.push(pt);
            }
        }
        if loop_pts.len() >= 2048 {
            break;
        }
    }
    if loop_pts.len() >= 2
        && len3(sub3(*loop_pts.first().unwrap(), *loop_pts.last().unwrap())) < 1e-4
    {
        loop_pts.pop();
    }
    if !bound_orient {
        loop_pts.reverse();
    }
    loop_pts
}

fn discretize_step_edge_curve(
    entities: &HashMap<u32, StepEntity>,
    ec_id: u32,
    orient: bool,
) -> Vec<[f32; 3]> {
    let Some(ec) = entities
        .get(&ec_id)
        .filter(|e| e.name == "EDGE_CURVE" && e.args.len() >= 5)
    else {
        return Vec::new();
    };
    let p_start = parse_ref(&ec.args[1]).and_then(|id| step_point(entities, id));
    let p_end = parse_ref(&ec.args[2]).and_then(|id| step_point(entities, id));
    let geom_id = parse_ref(&ec.args[3]);
    let same_sense = ec.args[4].trim() != ".F.";

    let mut pts = Vec::new();
    if let (Some(ps), Some(pe)) = (p_start, p_end) {
        let closed_circle = len3(sub3(ps, pe)) < 1e-4;
        if let Some(mut gid) = geom_id {
            for _ in 0..3 {
                if let Some(gent) = entities.get(&gid) {
                    if matches!(
                        gent.name.as_str(),
                        "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE"
                    ) {
                        if let Some(inner_id) = gent.args.get(1).and_then(|s| parse_ref(s)) {
                            gid = inner_id;
                            continue;
                        }
                    }
                }
                break;
            }
            if let Some(gent) = entities.get(&gid) {
                match gent.name.as_str() {
                    "CIRCLE" => {
                        if let Some((origin, ax_x, ax_y, _)) =
                            parse_step_axis2_from_surface(entities, gent)
                        {
                            let r = gent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            if closed_circle {
                                let segs = 28;
                                for k in 0..=segs {
                                    let t = (k as f32 / segs as f32) * std::f32::consts::TAU;
                                    let (s, c) = t.sin_cos();
                                    pts.push(add3(
                                        origin,
                                        add3(scale3(ax_x, c * r), scale3(ax_y, s * r)),
                                    ));
                                }
                            } else {
                                let ds = sub3(ps, origin);
                                let de = sub3(pe, origin);
                                let a0 = dot3(ds, ax_y).atan2(dot3(ds, ax_x));
                                let a1 = dot3(de, ax_y).atan2(dot3(de, ax_x));
                                let mut sweep = a1 - a0;
                                if same_sense {
                                    if sweep <= 0.0 {
                                        sweep += std::f32::consts::TAU;
                                    }
                                } else if sweep >= 0.0 {
                                    sweep -= std::f32::consts::TAU;
                                }
                                let segs = ((sweep.abs() / 0.22).ceil() as usize).clamp(4, 32);
                                for k in 0..=segs {
                                    let t = a0 + sweep * (k as f32 / segs as f32);
                                    let (s, c) = t.sin_cos();
                                    pts.push(add3(
                                        origin,
                                        add3(scale3(ax_x, c * r), scale3(ax_y, s * r)),
                                    ));
                                }
                            }
                        }
                    }
                    "ELLIPSE" => {
                        if let Some((origin, ax_x, ax_y, _)) =
                            parse_step_axis2_from_surface(entities, gent)
                        {
                            let rx = gent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            let ry = gent.args.get(3).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            if closed_circle {
                                let segs = 28;
                                for k in 0..=segs {
                                    let t = (k as f32 / segs as f32) * std::f32::consts::TAU;
                                    let (s, c) = t.sin_cos();
                                    pts.push(add3(
                                        origin,
                                        add3(scale3(ax_x, c * rx), scale3(ax_y, s * ry)),
                                    ));
                                }
                            } else {
                                let ds = sub3(ps, origin);
                                let de = sub3(pe, origin);
                                let a0 = (dot3(ds, ax_y) / ry.max(1e-6))
                                    .atan2(dot3(ds, ax_x) / rx.max(1e-6));
                                let a1 = (dot3(de, ax_y) / ry.max(1e-6))
                                    .atan2(dot3(de, ax_x) / rx.max(1e-6));
                                let mut sweep = a1 - a0;
                                if same_sense {
                                    if sweep <= 0.0 {
                                        sweep += std::f32::consts::TAU;
                                    }
                                } else if sweep >= 0.0 {
                                    sweep -= std::f32::consts::TAU;
                                }
                                let segs = ((sweep.abs() / 0.24).ceil() as usize).clamp(4, 28);
                                for k in 0..=segs {
                                    let t = a0 + sweep * (k as f32 / segs as f32);
                                    let (s, c) = t.sin_cos();
                                    pts.push(add3(
                                        origin,
                                        add3(scale3(ax_x, c * rx), scale3(ax_y, s * ry)),
                                    ));
                                }
                            }
                        }
                    }
                    "B_SPLINE_CURVE_WITH_KNOTS"
                    | "B_SPLINE_CURVE"
                    | "BEZIER_CURVE"
                    | "QUASI_UNIFORM_CURVE"
                    | "UNIFORM_CURVE" => {
                        let cp_pair = gent
                            .args
                            .iter()
                            .enumerate()
                            .find(|(_, a)| a.trim_start().starts_with('(') && a.contains('#'));
                        if let Some((cp_idx, cpa)) = cp_pair {
                            let cps: Vec<[f32; 3]> = parse_ref_list(cpa)
                                .into_iter()
                                .take(256)
                                .filter_map(|id| step_point(entities, id))
                                .collect();
                            if cps.len() >= 2 {
                                let n = cps.len();
                                let deg = if cp_idx >= 1 {
                                    gent.args[cp_idx - 1].trim().parse::<usize>().unwrap_or(3)
                                } else {
                                    3
                                }
                                .clamp(1, n - 1);
                                let mut weights = vec![1.0f32; n];
                                if let Some(w_arg) =
                                    gent.args.iter().find(|a| a.starts_with("WEIGHTS:"))
                                {
                                    let parsed_w =
                                        parse_f32_list(w_arg.trim_start_matches("WEIGHTS:"));
                                    if parsed_w.len() == n {
                                        weights = parsed_w;
                                    }
                                }
                                let list_args: Vec<&String> = gent.args[cp_idx + 1..]
                                    .iter()
                                    .filter(|a| {
                                        a.trim_start().starts_with('(')
                                            && !a.starts_with("WEIGHTS:")
                                    })
                                    .collect();
                                let knots = if list_args.len() >= 2 {
                                    let mults = parse_usize_list(list_args[0]);
                                    let vals = parse_f32_list(list_args[1]);
                                    expand_step_knots(&mults, &vals, n, deg)
                                } else {
                                    build_clamped_uniform_knots(n, deg)
                                };
                                let u0 = knots[deg];
                                let u1 = knots[n];
                                let samples = (n * 4).clamp(12, 48);
                                if (u1 - u0).abs() > 1e-7 {
                                    for k in 0..=samples {
                                        let u = u0 + (u1 - u0) * (k as f32 / samples as f32);
                                        let b = eval_bspline_basis(n, deg, &knots, u);
                                        let mut sp = [0.0f32; 3];
                                        let mut sw = 0.0f32;
                                        for ci in 0..n {
                                            let w = b[ci] * weights[ci].max(1e-5);
                                            if w != 0.0 {
                                                sp[0] += cps[ci][0] * w;
                                                sp[1] += cps[ci][1] * w;
                                                sp[2] += cps[ci][2] * w;
                                                sw += w;
                                            }
                                        }
                                        if sw > 1e-7 {
                                            pts.push([sp[0] / sw, sp[1] / sw, sp[2] / sw]);
                                        }
                                    }
                                } else {
                                    pts = eval_uniform_bspline_curve(&cps, 16);
                                }
                                if pts.len() >= 2 {
                                    let d_fwd = len3(sub3(pts[0], ps))
                                        + len3(sub3(*pts.last().unwrap(), pe));
                                    let d_rev = len3(sub3(pts[0], pe))
                                        + len3(sub3(*pts.last().unwrap(), ps));
                                    if (!same_sense && (d_rev - d_fwd).abs() < 1e-3)
                                        || d_rev + 1e-4 < d_fwd
                                    {
                                        pts.reverse();
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if pts.is_empty() {
            pts.push(ps);
            pts.push(pe);
        }
    }
    if !orient {
        pts.reverse();
    }
    pts
}

fn eval_uniform_bspline_curve(cps: &[[f32; 3]], samples: usize) -> Vec<[f32; 3]> {
    let n = cps.len();
    if n <= 2 {
        return cps.to_vec();
    }
    let degree = 3usize.min(n - 1);
    let mut knots = Vec::with_capacity(n + degree + 1);
    for _ in 0..=degree {
        knots.push(0.0f32);
    }
    let interior = n - degree - 1;
    for k in 1..=interior {
        knots.push(k as f32 / (interior + 1) as f32);
    }
    for _ in 0..=degree {
        knots.push(1.0f32);
    }
    let mut out = Vec::with_capacity(samples + 1);
    for s in 0..=samples {
        let u = (s as f32 / samples as f32).clamp(0.0, 0.999999);
        out.push(de_boor(degree, &knots, cps, u));
    }
    if let Some(last) = cps.last() {
        if let Some(o_last) = out.last_mut() {
            *o_last = *last;
        }
    }
    out
}

fn de_boor(p: usize, knots: &[f32], cps: &[[f32; 3]], u: f32) -> [f32; 3] {
    let n = cps.len() - 1;
    let mut k = p;
    while k < n && u >= knots[k + 1] {
        k += 1;
    }
    let mut d: Vec<[f32; 3]> = (0..=p).map(|j| cps[(k - p + j).min(n)]).collect();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let denom = knots[j + 1 + k - r] - knots[j + k - p];
            let alpha = if denom.abs() > 1e-6 {
                (u - knots[j + k - p]) / denom
            } else {
                0.0
            };
            d[j] = [
                (1.0 - alpha) * d[j - 1][0] + alpha * d[j][0],
                (1.0 - alpha) * d[j - 1][1] + alpha * d[j][1],
                (1.0 - alpha) * d[j - 1][2] + alpha * d[j][2],
            ];
        }
    }
    d[p]
}

fn tessellate_planar_face_with_holes(
    outer: &[[f32; 3]],
    holes: &[Vec<[f32; 3]>],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) {
    let project = |p: [f32; 3]| -> [f32; 2] {
        let d = sub3(p, origin);
        [dot3(d, ax_x), dot3(d, ax_y)]
    };

    let mut poly2d: Vec<[f32; 2]> = outer.iter().map(|&p| project(p)).collect();
    let mut poly3d: Vec<[f32; 3]> = outer.to_vec();

    if signed_area_2d(&poly2d) < 0.0 {
        poly2d.reverse();
        poly3d.reverse();
    }

    for hole in holes {
        if hole.len() < 3 || poly2d.len() > 1536 {
            continue;
        }
        let mut h2: Vec<[f32; 2]> = hole.iter().map(|&p| project(p)).collect();
        let mut h3: Vec<[f32; 3]> = hole.clone();
        if signed_area_2d(&h2) > 0.0 {
            h2.reverse();
            h3.reverse();
        }
        let (hi, _) = h2
            .iter()
            .enumerate()
            .max_by(|a, b| a.1[0].partial_cmp(&b.1[0]).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap();
        let hp = h2[hi];
        let (oi, _) = poly2d
            .iter()
            .enumerate()
            .min_by(|a, b| {
                let da = (a.1[0] - hp[0]).hypot(a.1[1] - hp[1]);
                let db = (b.1[0] - hp[0]).hypot(b.1[1] - hp[1]);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();
        let mut new2 = Vec::with_capacity(poly2d.len() + h2.len() + 2);
        let mut new3 = Vec::with_capacity(poly3d.len() + h3.len() + 2);
        new2.extend_from_slice(&poly2d[..=oi]);
        new3.extend_from_slice(&poly3d[..=oi]);
        for k in 0..=h2.len() {
            let idx = (hi + k) % h2.len();
            new2.push(h2[idx]);
            new3.push(h3[idx]);
        }
        new2.extend_from_slice(&poly2d[oi..]);
        new3.extend_from_slice(&poly3d[oi..]);
        poly2d = new2;
        poly3d = new3;
    }

    let tris = ear_clip_triangulate(&poly2d);
    let base = mesh.positions.len() as u32;
    for &pt in &poly3d {
        mesh.positions.push(pt);
        mesh.colors.push(rgb);
    }
    for [a, b, c] in tris {
        if mesh.indices.len() / 3 >= MAX_STEP_TRIS {
            break;
        }
        mesh.indices.push(base + a as u32);
        mesh.indices.push(base + b as u32);
        mesh.indices.push(base + c as u32);
    }
}

#[allow(clippy::too_many_arguments)]
fn tessellate_cylinder_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    radius: f32,
    same_sense: bool,
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) {
    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;
    let mut angles = Vec::with_capacity(loop_pts.len());
    for &pt in loop_pts {
        let d = sub3(pt, origin);
        let z = dot3(d, ax_z);
        z_min = z_min.min(z);
        z_max = z_max.max(z);
        angles.push(dot3(d, ax_y).atan2(dot3(d, ax_x)));
    }
    if (z_max - z_min).abs() < 1e-5 {
        return;
    }
    let (a_start, a_sweep) = compute_angular_span(&angles);
    let segs_u = ((a_sweep.abs() / 0.22).ceil() as usize).clamp(6, 36);
    let segs_v = 2usize;
    let base = mesh.positions.len() as u32;
    for iv in 0..=segs_v {
        let z = z_min + (z_max - z_min) * (iv as f32 / segs_v as f32);
        for iu in 0..=segs_u {
            let a = a_start + a_sweep * (iu as f32 / segs_u as f32);
            let (s, c) = a.sin_cos();
            let rad_dir = add3(scale3(ax_x, c), scale3(ax_y, s));
            mesh.positions
                .push(add3(add3(origin, scale3(ax_z, z)), scale3(rad_dir, radius)));
            mesh.colors.push(rgb);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, &mut mesh.indices);
}

#[allow(clippy::too_many_arguments)]
fn tessellate_cone_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    radius: f32,
    semi_angle: f32,
    same_sense: bool,
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) {
    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;
    let mut angles = Vec::with_capacity(loop_pts.len());
    for &pt in loop_pts {
        let d = sub3(pt, origin);
        let z = dot3(d, ax_z);
        z_min = z_min.min(z);
        z_max = z_max.max(z);
        angles.push(dot3(d, ax_y).atan2(dot3(d, ax_x)));
    }
    if (z_max - z_min).abs() < 1e-5 {
        return;
    }
    let (a_start, a_sweep) = compute_angular_span(&angles);
    let segs_u = ((a_sweep.abs() / 0.22).ceil() as usize).clamp(6, 36);
    let segs_v = 2usize;
    let tan_a = semi_angle.tan();
    let base = mesh.positions.len() as u32;
    for iv in 0..=segs_v {
        let z = z_min + (z_max - z_min) * (iv as f32 / segs_v as f32);
        let r = (radius + z * tan_a).max(0.0);
        for iu in 0..=segs_u {
            let a = a_start + a_sweep * (iu as f32 / segs_u as f32);
            let (s, c) = a.sin_cos();
            let rad_dir = add3(scale3(ax_x, c), scale3(ax_y, s));
            mesh.positions
                .push(add3(add3(origin, scale3(ax_z, z)), scale3(rad_dir, r)));
            mesh.colors.push(rgb);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, &mut mesh.indices);
}

#[allow(clippy::too_many_arguments)]
fn tessellate_sphere_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    radius: f32,
    same_sense: bool,
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) {
    let (mut lat_min, mut lat_max) = (
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::FRAC_PI_2,
    );
    let mut angles = Vec::new();
    if !loop_pts.is_empty() {
        lat_min = f32::INFINITY;
        lat_max = f32::NEG_INFINITY;
        for &pt in loop_pts {
            let d = normalize3(sub3(pt, origin));
            let lat = dot3(d, ax_z).clamp(-1.0, 1.0).asin();
            lat_min = lat_min.min(lat);
            lat_max = lat_max.max(lat);
            angles.push(dot3(d, ax_y).atan2(dot3(d, ax_x)));
        }
        if (lat_max - lat_min).abs() < 0.05 {
            lat_min = -std::f32::consts::FRAC_PI_2;
            lat_max = std::f32::consts::FRAC_PI_2;
        }
    }
    let (a_start, a_sweep) = if angles.is_empty() {
        (0.0, std::f32::consts::TAU)
    } else {
        compute_angular_span(&angles)
    };
    let segs_u = ((a_sweep.abs() / 0.24).ceil() as usize).clamp(8, 28);
    let segs_v = (((lat_max - lat_min).abs() / 0.24).ceil() as usize).clamp(4, 16);
    let base = mesh.positions.len() as u32;
    for iv in 0..=segs_v {
        let lat = lat_min + (lat_max - lat_min) * (iv as f32 / segs_v as f32);
        let (sl, cl) = lat.sin_cos();
        for iu in 0..=segs_u {
            let lon = a_start + a_sweep * (iu as f32 / segs_u as f32);
            let (s, c) = lon.sin_cos();
            let dir = add3(
                add3(scale3(ax_x, cl * c), scale3(ax_y, cl * s)),
                scale3(ax_z, sl),
            );
            mesh.positions.push(add3(origin, scale3(dir, radius)));
            mesh.colors.push(rgb);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, &mut mesh.indices);
}

#[allow(clippy::too_many_arguments)]
fn tessellate_torus_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    major_r: f32,
    minor_r: f32,
    same_sense: bool,
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) {
    let mut u_angles = Vec::new();
    let mut v_angles = Vec::new();
    for &pt in loop_pts {
        let d = sub3(pt, origin);
        let x = dot3(d, ax_x);
        let y = dot3(d, ax_y);
        let z = dot3(d, ax_z);
        u_angles.push(y.atan2(x));
        v_angles.push(z.atan2(x.hypot(y) - major_r));
    }
    let (u0, us) = if u_angles.is_empty() {
        (0.0, std::f32::consts::TAU)
    } else {
        compute_angular_span(&u_angles)
    };
    let (v0, vs) = if v_angles.is_empty() {
        (0.0, std::f32::consts::TAU)
    } else {
        compute_angular_span(&v_angles)
    };
    let segs_u = ((us.abs() / 0.25).ceil() as usize).clamp(8, 28);
    let segs_v = ((vs.abs() / 0.30).ceil() as usize).clamp(6, 18);
    let base = mesh.positions.len() as u32;
    for iv in 0..=segs_v {
        let v = v0 + vs * (iv as f32 / segs_v as f32);
        let (sv, cv) = v.sin_cos();
        for iu in 0..=segs_u {
            let u = u0 + us * (iu as f32 / segs_u as f32);
            let (su, cu) = u.sin_cos();
            let rad_dir = add3(scale3(ax_x, cu), scale3(ax_y, su));
            mesh.positions.push(add3(
                add3(origin, scale3(rad_dir, major_r + minor_r * cv)),
                scale3(ax_z, minor_r * sv),
            ));
            mesh.colors.push(rgb);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, &mut mesh.indices);
}

fn build_clamped_uniform_knots(n_ctrl: usize, deg: usize) -> Vec<f32> {
    let p = deg.min(n_ctrl.saturating_sub(1));
    let m = n_ctrl + p + 1;
    let mut knots = vec![0.0f32; m];
    let interior = n_ctrl.saturating_sub(p + 1);
    for i in 0..=p {
        knots[i] = 0.0;
        knots[m - 1 - i] = 1.0;
    }
    for i in 1..=interior {
        knots[p + i] = i as f32 / (interior + 1) as f32;
    }
    knots
}

fn expand_step_knots(mults: &[usize], vals: &[f32], n_ctrl: usize, deg: usize) -> Vec<f32> {
    if mults.len() == vals.len() && !vals.is_empty() {
        let mut out = Vec::new();
        for (&m, &v) in mults.iter().zip(vals.iter()) {
            for _ in 0..m.min(32) {
                out.push(v);
            }
            if out.len() > n_ctrl + deg + 16 {
                break;
            }
        }
        if out.len() == n_ctrl + deg + 1 && out.last() > out.first() {
            return out;
        }
    }
    build_clamped_uniform_knots(n_ctrl, deg)
}

fn eval_bspline_basis(n_ctrl: usize, deg: usize, knots: &[f32], u: f32) -> Vec<f32> {
    let p = deg.min(n_ctrl.saturating_sub(1));
    let mut basis = vec![0.0f32; n_ctrl];
    if n_ctrl == 0 || knots.len() < n_ctrl + p + 1 {
        return basis;
    }
    let u_min = knots[p];
    let u_max = knots[n_ctrl];
    let span_eps = 1e-6 * (u_max - u_min).abs().max(1.0);
    let u_clamped = u.clamp(u_min, u_max);
    if u_clamped >= u_max - span_eps {
        for i in (0..n_ctrl).rev() {
            if knots[i] < knots[i + 1] && knots[i] <= u_max {
                basis[i] = 1.0;
                break;
            }
        }
    } else {
        for i in 0..n_ctrl {
            if u_clamped >= knots[i] && u_clamped < knots[i + 1] {
                basis[i] = 1.0;
                break;
            }
        }
    }
    for k in 1..=p {
        let mut next = vec![0.0f32; n_ctrl];
        for i in 0..n_ctrl {
            let d1 = knots[i + k] - knots[i];
            let t1 = if d1.abs() > 1e-7 {
                ((u_clamped - knots[i]) / d1) * basis[i]
            } else {
                0.0
            };
            let d2 = knots[i + k + 1] - knots[i + 1];
            let t2 = if i + 1 < n_ctrl && d2.abs() > 1e-7 {
                ((knots[i + k + 1] - u_clamped) / d2) * basis[i + 1]
            } else {
                0.0
            };
            next[i] = t1 + t2;
        }
        basis = next;
    }
    basis
}

fn is_nested_paren_list(s: &str) -> bool {
    s.trim_start()
        .strip_prefix('(')
        .map_or(false, |rest| rest.trim_start().starts_with('('))
}

struct NurbsSurface {
    nu: usize,
    nv: usize,
    u_deg: usize,
    v_deg: usize,
    grid: Vec<Vec<[f32; 3]>>,
    weights: Vec<Vec<f32>>,
    u_knots: Vec<f32>,
    v_knots: Vec<f32>,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
}

impl NurbsSurface {
    fn eval(&self, u: f32, v: f32) -> [f32; 3] {
        let bu = eval_bspline_basis(self.nu, self.u_deg, &self.u_knots, u);
        let bv = eval_bspline_basis(self.nv, self.v_deg, &self.v_knots, v);
        let mut sum_p = [0.0f32; 3];
        let mut sum_w = 0.0f32;
        for ci in 0..self.nu {
            let bi = bu[ci];
            if bi == 0.0 {
                continue;
            }
            for cj in 0..self.nv {
                let bj = bv[cj];
                if bj == 0.0 {
                    continue;
                }
                let w = bi * bj * self.weights[ci][cj].max(1e-5);
                let pt = self.grid[ci][cj];
                sum_p[0] += pt[0] * w;
                sum_p[1] += pt[1] * w;
                sum_p[2] += pt[2] * w;
                sum_w += w;
            }
        }
        if sum_w > 1e-7 {
            [sum_p[0] / sum_w, sum_p[1] / sum_w, sum_p[2] / sum_w]
        } else {
            self.grid[0][0]
        }
    }

    fn eval_with_derivs(&self, u: f32, v: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let u = u.clamp(self.u0, self.u1);
        let v = v.clamp(self.v0, self.v1);
        let p = self.eval(u, v);
        let du_step = ((self.u1 - self.u0) * 1e-4).max(1e-6);
        let dv_step = ((self.v1 - self.v0) * 1e-4).max(1e-6);
        let ua = (u - du_step).max(self.u0);
        let ub = (u + du_step).min(self.u1);
        let va = (v - dv_step).max(self.v0);
        let vb = (v + dv_step).min(self.v1);
        let du = if (ub - ua).abs() > 1e-9 {
            scale3(sub3(self.eval(ub, v), self.eval(ua, v)), 1.0 / (ub - ua))
        } else {
            [1.0, 0.0, 0.0]
        };
        let dv = if (vb - va).abs() > 1e-9 {
            scale3(sub3(self.eval(u, vb), self.eval(u, va)), 1.0 / (vb - va))
        } else {
            [0.0, 1.0, 0.0]
        };
        (p, du, dv)
    }

    fn project_point_to_uv(&self, q: [f32; 3], coarse: &[(f32, f32, [f32; 3])]) -> ([f32; 2], f32) {
        let mut best_u = 0.5 * (self.u0 + self.u1);
        let mut best_v = 0.5 * (self.v0 + self.v1);
        let mut best_d2 = f32::INFINITY;
        for &(cu, cv, cp) in coarse {
            let d = sub3(cp, q);
            let d2 = dot3(d, d);
            if d2 < best_d2 {
                best_d2 = d2;
                best_u = cu;
                best_v = cv;
            }
        }
        let mut u = best_u;
        let mut v = best_v;
        let mut cur_d2 = best_d2;
        for _ in 0..6 {
            let (p, du, dv) = self.eval_with_derivs(u, v);
            let r = sub3(p, q);
            cur_d2 = dot3(r, r);
            if cur_d2 < 1e-10 {
                break;
            }
            let a = dot3(du, du) + 1e-8;
            let b = dot3(du, dv);
            let c = dot3(dv, dv) + 1e-8;
            let rhs0 = -dot3(du, r);
            let rhs1 = -dot3(dv, r);
            let det = a * c - b * b;
            if det.abs() < 1e-12 {
                break;
            }
            let step_u = (c * rhs0 - b * rhs1) / det;
            let step_v = (-b * rhs0 + a * rhs1) / det;
            let mut alpha = 1.0f32;
            let mut improved = false;
            for _ in 0..4 {
                let nu = (u + alpha * step_u).clamp(self.u0, self.u1);
                let nv = (v + alpha * step_v).clamp(self.v0, self.v1);
                let nd = sub3(self.eval(nu, nv), q);
                let nd2 = dot3(nd, nd);
                if nd2 < cur_d2 {
                    u = nu;
                    v = nv;
                    cur_d2 = nd2;
                    improved = true;
                    break;
                }
                alpha *= 0.5;
            }
            if !improved {
                break;
            }
        }
        ([u, v], cur_d2.sqrt())
    }
}

fn point_in_poly_2d_f64(pt: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let yi = poly[i][1];
        let yj = poly[j][1];
        let xi = poly[i][0];
        let xj = poly[j][0];
        if ((yi > pt[1]) != (yj > pt[1]))
            && (pt[0] < (xj - xi) * (pt[1] - yi) / (yj - yi + 1e-30) + xi)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_sq_point_to_poly_edges_2d(pt: [f64; 2], poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    if n < 2 {
        return f64::INFINITY;
    }
    let mut best = f64::INFINITY;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 1e-20 {
            (((pt[0] - a[0]) * dx + (pt[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = a[0] + t * dx;
        let py = a[1] + t * dy;
        let d2 = (pt[0] - px) * (pt[0] - px) + (pt[1] - py) * (pt[1] - py);
        if d2 < best {
            best = d2;
        }
    }
    best
}

fn poly_area_2d_f64(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut s = 0.0f64;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        s += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * s.abs()
}

fn delaunay_triangulate_2d(points: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 || n > MAX_DELAUNAY_PTS {
        return Vec::new();
    }
    let mut pts = Vec::with_capacity(n + 3);
    pts.extend_from_slice(points);
    let (s0, s1, s2) = (n, n + 1, n + 2);
    pts.push([-10.0, -10.0]);
    pts.push([20.0, -10.0]);
    pts.push([5.0, 20.0]);

    let in_circumcircle = |tri: [usize; 3], p: [f64; 2]| -> bool {
        let a = pts[tri[0]];
        let b = pts[tri[1]];
        let c = pts[tri[2]];
        let (ax, ay) = (a[0] - p[0], a[1] - p[1]);
        let (bx, by) = (b[0] - p[0], b[1] - p[1]);
        let (cx, cy) = (c[0] - p[0], c[1] - p[1]);
        let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
        let orient = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let det = ax * (by * c2 - b2 * cy) - ay * (bx * c2 - b2 * cx) + a2 * (bx * cy - by * cx);
        if orient >= 0.0 { det > 1e-12 } else { det < -1e-12 }
    };

    let mut tris: Vec<[usize; 3]> = vec![[s0, s1, s2]];
    for pi in 0..n {
        let p = pts[pi];
        let mut bad = Vec::new();
        let mut keep = Vec::with_capacity(tris.len());
        for t in tris {
            if in_circumcircle(t, p) {
                bad.push(t);
            } else {
                keep.push(t);
            }
        }
        let mut edges: Vec<(usize, usize)> = Vec::with_capacity(bad.len() * 3);
        for t in &bad {
            edges.push((t[0], t[1]));
            edges.push((t[1], t[2]));
            edges.push((t[2], t[0]));
        }
        for i in 0..edges.len() {
            let (u, v) = edges[i];
            let mut shared = false;
            for j in 0..edges.len() {
                if i != j
                    && ((edges[j].0 == u && edges[j].1 == v)
                        || (edges[j].0 == v && edges[j].1 == u))
                {
                    shared = true;
                    break;
                }
            }
            if !shared {
                keep.push([u, v, pi]);
            }
        }
        tris = keep;
    }

    tris.into_iter()
        .filter(|t| t[0] < n && t[1] < n && t[2] < n)
        .collect()
}

fn tessellate_bspline_surface(
    entities: &HashMap<u32, StepEntity>,
    sent: &StepEntity,
    outer_loop: &[[f32; 3]],
    inner_loops: &[Vec<[f32; 3]>],
    same_sense: bool,
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) -> bool {
    let Some((grid_idx, grid_arg)) = sent
        .args
        .iter()
        .enumerate()
        .find(|(_, a)| is_nested_paren_list(a) && a.contains('#'))
    else {
        return false;
    };
    let gtrim = grid_arg.trim();
    if !gtrim.starts_with('(') || !gtrim.ends_with(')') {
        return false;
    }
    let rows_raw = split_step_args(&gtrim[1..gtrim.len() - 1]);
    let mut grid: Vec<Vec<[f32; 3]>> = Vec::new();
    for r in rows_raw.into_iter().take(64) {
        let row: Vec<[f32; 3]> = parse_ref_list(&r)
            .into_iter()
            .take(64)
            .filter_map(|id| step_point(entities, id))
            .collect();
        if row.len() >= 2 {
            grid.push(row);
        }
    }
    if grid.len() < 2 {
        return false;
    }
    let nu = grid.len();
    let nv = grid[0].len();
    if grid.iter().any(|r| r.len() != nv) {
        return false;
    }

    let u_deg = if grid_idx >= 2 {
        sent.args[grid_idx - 2].trim().parse::<usize>().unwrap_or(3)
    } else {
        3
    }
    .clamp(1, nu - 1);
    let v_deg = if grid_idx >= 1 {
        sent.args[grid_idx - 1].trim().parse::<usize>().unwrap_or(3)
    } else {
        3
    }
    .clamp(1, nv - 1);

    let mut weights: Vec<Vec<f32>> = vec![vec![1.0f32; nv]; nu];
    if let Some(w_arg) = sent.args.iter().find(|a| a.starts_with("WEIGHTS:")) {
        let raw = w_arg.trim_start_matches("WEIGHTS:").trim();
        if is_nested_paren_list(raw) && raw.ends_with(')') {
            let w_rows = split_step_args(&raw[1..raw.len() - 1]);
            if w_rows.len() == nu {
                let mut parsed_w = Vec::with_capacity(nu);
                for wr in w_rows {
                    let row_vals = parse_f32_list(&wr);
                    if row_vals.len() == nv {
                        parsed_w.push(row_vals);
                    }
                }
                if parsed_w.len() == nu {
                    weights = parsed_w;
                }
            }
        }
    }

    let list_args: Vec<&String> = sent.args[grid_idx + 1..]
        .iter()
        .filter(|a| {
            let t = a.trim_start();
            t.starts_with('(') && !is_nested_paren_list(t) && !t.starts_with("WEIGHTS:")
        })
        .collect();
    let (u_knots, v_knots) = if list_args.len() >= 4 {
        let u_mults = parse_usize_list(list_args[0]);
        let v_mults = parse_usize_list(list_args[1]);
        let u_vals = parse_f32_list(list_args[2]);
        let v_vals = parse_f32_list(list_args[3]);
        (
            expand_step_knots(&u_mults, &u_vals, nu, u_deg),
            expand_step_knots(&v_mults, &v_vals, nv, v_deg),
        )
    } else {
        (
            build_clamped_uniform_knots(nu, u_deg),
            build_clamped_uniform_knots(nv, v_deg),
        )
    };

    let (u0, u1) = (u_knots[u_deg], u_knots[nu]);
    let (v0, v1) = (v_knots[v_deg], v_knots[nv]);
    if (u1 - u0).abs() < 1e-7 || (v1 - v0).abs() < 1e-7 {
        return false;
    }

    let surf = NurbsSurface {
        nu,
        nv,
        u_deg,
        v_deg,
        grid,
        weights,
        u_knots,
        v_knots,
        u0,
        u1,
        v0,
        v1,
    };

    if outer_loop.len() >= 3 && outer_loop.len() <= 220 {
        let cg = 14usize;
        let mut coarse = Vec::with_capacity((cg + 1) * (cg + 1));
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        for i in 0..=cg {
            let u = u0 + (u1 - u0) * (i as f32 / cg as f32);
            for j in 0..=cg {
                let v = v0 + (v1 - v0) * (j as f32 / cg as f32);
                let pt = surf.eval(u, v);
                for k in 0..3 {
                    bmin[k] = bmin[k].min(pt[k]);
                    bmax[k] = bmax[k].max(pt[k]);
                }
                coarse.push((u, v, pt));
            }
        }
        let diag = len3(sub3(bmax, bmin)).max(1e-4);

        let mut outer_uv_raw = Vec::with_capacity(outer_loop.len());
        let mut err_sum = 0.0f32;
        for &q in outer_loop {
            let (uv, err) = surf.project_point_to_uv(q, &coarse);
            err_sum += err;
            outer_uv_raw.push((uv, q));
        }
        let avg_err = err_sum / outer_loop.len() as f32;

        let (mut u_lo, mut u_hi, mut v_lo, mut v_hi) =
            (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for &(uv, _) in &outer_uv_raw {
            u_lo = u_lo.min(uv[0]);
            u_hi = u_hi.max(uv[0]);
            v_lo = v_lo.min(uv[1]);
            v_hi = v_hi.max(uv[1]);
        }
        let u_span = (u_hi - u_lo) as f64;
        let v_span = (v_hi - v_lo) as f64;

        if u_span > 1e-6 && v_span > 1e-6 && avg_err < diag * 0.18 {
            let to_norm = |uv: [f32; 2]| -> [f64; 2] {
                [
                    (uv[0] as f64 - u_lo as f64) / u_span,
                    (uv[1] as f64 - v_lo as f64) / v_span,
                ]
            };
            let from_norm = |nuv: [f64; 2]| -> [f32; 2] {
                [
                    (u_lo as f64 + nuv[0] * u_span) as f32,
                    (v_lo as f64 + nuv[1] * v_span) as f32,
                ]
            };

            let mut outer_norm: Vec<[f64; 2]> = Vec::with_capacity(outer_uv_raw.len());
            let mut outer_3d: Vec<[f32; 3]> = Vec::with_capacity(outer_uv_raw.len());
            for &(uv, q3) in &outer_uv_raw {
                let np = to_norm(uv);
                if outer_norm.last().map_or(true, |prev| {
                    (np[0] - prev[0]).powi(2) + (np[1] - prev[1]).powi(2) > 1e-8
                }) {
                    outer_norm.push(np);
                    outer_3d.push(q3);
                }
            }
            if outer_norm.len() > 2 {
                let f = outer_norm[0];
                let l = *outer_norm.last().unwrap();
                if (f[0] - l[0]).powi(2) + (f[1] - l[1]).powi(2) < 1e-8 {
                    outer_norm.pop();
                    outer_3d.pop();
                }
            }

            if outer_norm.len() >= 3 && poly_area_2d_f64(&outer_norm) > 1e-5 {
                let mut hole_polys_norm: Vec<Vec<[f64; 2]>> = Vec::new();
                let mut hole_polys_3d: Vec<Vec<[f32; 3]>> = Vec::new();
                for hloop in inner_loops {
                    if hloop.len() < 3 || hloop.len() > 100 {
                        continue;
                    }
                    let mut hn = Vec::with_capacity(hloop.len());
                    let mut h3 = Vec::with_capacity(hloop.len());
                    for &q in hloop {
                        let (uv, _) = surf.project_point_to_uv(q, &coarse);
                        let np = to_norm(uv);
                        if hn.last().map_or(true, |prev: &[f64; 2]| {
                            (np[0] - prev[0]).powi(2) + (np[1] - prev[1]).powi(2) > 1e-8
                        }) {
                            hn.push(np);
                            h3.push(q);
                        }
                    }
                    if hn.len() >= 3 && poly_area_2d_f64(&hn) > 1e-6 {
                        hole_polys_norm.push(hn);
                        hole_polys_3d.push(h3);
                    }
                }

                let mut tri_pts_norm: Vec<[f64; 2]> = Vec::new();
                let mut tri_snap_3d: Vec<Option<[f32; 3]>> = Vec::new();
                for (np, q3) in outer_norm.iter().zip(outer_3d.iter()) {
                    tri_pts_norm.push(*np);
                    tri_snap_3d.push(Some(*q3));
                }
                for (hp, h3) in hole_polys_norm.iter().zip(hole_polys_3d.iter()) {
                    for (np, q3) in hp.iter().zip(h3.iter()) {
                        if tri_pts_norm.len() >= MAX_DELAUNAY_PTS {
                            break;
                        }
                        tri_pts_norm.push(*np);
                        tri_snap_3d.push(Some(*q3));
                    }
                }

                let su = (nu * 3).clamp(8, 16);
                let sv = (nv * 3).clamp(8, 16);
                let margin = (0.35 / su.max(sv) as f64).powi(2);
                'grid: for i in 1..su {
                    let fu = i as f64 / su as f64;
                    for j in 1..sv {
                        if tri_pts_norm.len() >= MAX_DELAUNAY_PTS {
                            break 'grid;
                        }
                        let fv = j as f64 / sv as f64;
                        let cand = [fu, fv];
                        if !point_in_poly_2d_f64(cand, &outer_norm) {
                            continue;
                        }
                        if dist_sq_point_to_poly_edges_2d(cand, &outer_norm) < margin {
                            continue;
                        }
                        if hole_polys_norm.iter().any(|hp| {
                            point_in_poly_2d_f64(cand, hp)
                                || dist_sq_point_to_poly_edges_2d(cand, hp) < margin
                        }) {
                            continue;
                        }
                        tri_pts_norm.push(cand);
                        tri_snap_3d.push(None);
                    }
                }

                let raw_tris = delaunay_triangulate_2d(&tri_pts_norm);
                let mut kept_tris: Vec<[usize; 3]> = Vec::with_capacity(raw_tris.len());
                for t in raw_tris {
                    let (pa, pb, pc) =
                        (tri_pts_norm[t[0]], tri_pts_norm[t[1]], tri_pts_norm[t[2]]);
                    let cent = [(pa[0] + pb[0] + pc[0]) / 3.0, (pa[1] + pb[1] + pc[1]) / 3.0];
                    if !point_in_poly_2d_f64(cent, &outer_norm) {
                        continue;
                    }
                    if hole_polys_norm
                        .iter()
                        .any(|hp| point_in_poly_2d_f64(cent, hp))
                    {
                        continue;
                    }
                    let mids = [
                        [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5],
                        [(pb[0] + pc[0]) * 0.5, (pb[1] + pc[1]) * 0.5],
                        [(pc[0] + pa[0]) * 0.5, (pc[1] + pa[1]) * 0.5],
                    ];
                    let mut bridges = false;
                    for mid in mids {
                        let on_outer = dist_sq_point_to_poly_edges_2d(mid, &outer_norm) < 1e-6;
                        if !on_outer && !point_in_poly_2d_f64(mid, &outer_norm) {
                            bridges = true;
                            break;
                        }
                        if hole_polys_norm.iter().any(|hp| {
                            let on_hole = dist_sq_point_to_poly_edges_2d(mid, hp) < 1e-6;
                            !on_hole && point_in_poly_2d_f64(mid, hp)
                        }) {
                            bridges = true;
                            break;
                        }
                    }
                    if bridges {
                        continue;
                    }
                    let area2 =
                        (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]);
                    if area2.abs() < 1e-12 {
                        continue;
                    }
                    let ccw = if area2 > 0.0 {
                        [t[0], t[1], t[2]]
                    } else {
                        [t[0], t[2], t[1]]
                    };
                    kept_tris.push(if same_sense {
                        ccw
                    } else {
                        [ccw[0], ccw[2], ccw[1]]
                    });
                }

                if !kept_tris.is_empty() {
                    let base = mesh.positions.len() as u32;
                    for (np, snap) in tri_pts_norm.iter().zip(tri_snap_3d.iter()) {
                        let uv = from_norm(*np);
                        let p_surf = surf.eval(uv[0], uv[1]);
                        let p_final = if let Some(q3) = snap {
                            if len3(sub3(p_surf, *q3)) < diag * 0.025 {
                                *q3
                            } else {
                                p_surf
                            }
                        } else {
                            p_surf
                        };
                        mesh.positions.push(p_final);
                        mesh.colors.push(rgb);
                    }
                    for t in kept_tris {
                        if mesh.indices.len() / 3 >= MAX_STEP_TRIS {
                            break;
                        }
                        mesh.indices.push(base + t[0] as u32);
                        mesh.indices.push(base + t[1] as u32);
                        mesh.indices.push(base + t[2] as u32);
                    }
                    return true;
                }
            }
        }
    }

    let su = (nu * 3).clamp(8, 22);
    let sv = (nv * 3).clamp(8, 22);
    let base = mesh.positions.len() as u32;
    for i in 0..=su {
        let u = u0 + (u1 - u0) * (i as f32 / su as f32);
        for j in 0..=sv {
            let v = v0 + (v1 - v0) * (j as f32 / sv as f32);
            mesh.positions.push(surf.eval(u, v));
            mesh.colors.push(rgb);
        }
    }
    emit_grid_indices(base, sv, su, same_sense, &mut mesh.indices);
    true
}

fn tessellate_step_extrusion_surface(
    entities: &HashMap<u32, StepEntity>,
    sent: &StepEntity,
    outer_loop: &[[f32; 3]],
    same_sense: bool,
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) -> bool {
    if outer_loop.len() < 3 || sent.args.len() < 3 {
        return false;
    }
    let Some(dir_id) = parse_ref(&sent.args[2]) else {
        return false;
    };
    let dir_vec = match entities.get(&dir_id) {
        Some(v) if v.name == "VECTOR" && v.args.len() >= 2 => {
            parse_ref(&v.args[1]).and_then(|d| step_dir(entities, d))
        }
        _ => step_dir(entities, dir_id),
    };
    let Some(ext_dir) = dir_vec.map(normalize3) else {
        return false;
    };
    let mut t_min = f32::INFINITY;
    let mut t_max = f32::NEG_INFINITY;
    for &p in outer_loop {
        let t = dot3(p, ext_dir);
        t_min = t_min.min(t);
        t_max = t_max.max(t);
    }
    if (t_max - t_min).abs() < 1e-5 {
        return false;
    }
    let mut profile: Vec<[f32; 3]> = outer_loop
        .iter()
        .copied()
        .filter(|&p| (dot3(p, ext_dir) - t_min).abs() < (t_max - t_min) * 0.25)
        .collect();
    profile.dedup_by(|a, b| len3(sub3(*a, *b)) < 1e-4);
    if profile.len() < 2 {
        return false;
    }
    let span = t_max - t_min;
    let base = mesh.positions.len() as u32;
    let np = profile.len();
    for v_step in 0..=1 {
        let shift = scale3(ext_dir, v_step as f32 * span);
        for &p in &profile {
            mesh.positions.push(add3(p, shift));
            mesh.colors.push(rgb);
        }
    }
    emit_grid_indices(base, np - 1, 1, same_sense, &mut mesh.indices);
    true
}

fn tessellate_step_revolution_surface(
    entities: &HashMap<u32, StepEntity>,
    sent: &StepEntity,
    outer_loop: &[[f32; 3]],
    same_sense: bool,
    rgb: [u8; 3],
    mesh: &mut ThumbMesh,
) -> bool {
    if outer_loop.len() < 3 || sent.args.len() < 3 {
        return false;
    }
    let Some(ax_id) = parse_ref(&sent.args[2]) else {
        return false;
    };
    let Some((origin, ax_x, ax_y, ax_z)) = parse_step_axis2(entities, ax_id) else {
        return false;
    };
    let mut angles = Vec::new();
    let mut rz_pts: Vec<(f32, f32)> = Vec::new();
    for &p in outer_loop {
        let d = sub3(p, origin);
        let x = dot3(d, ax_x);
        let y = dot3(d, ax_y);
        let z = dot3(d, ax_z);
        angles.push(y.atan2(x));
        rz_pts.push(((x * x + y * y).sqrt(), z));
    }
    rz_pts.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut profile: Vec<(f32, f32)> = Vec::new();
    for pt in rz_pts {
        if profile
            .last()
            .map(|l| (l.1 - pt.1).abs() > 1e-4 || (l.0 - pt.0).abs() > 1e-4)
            .unwrap_or(true)
        {
            profile.push(pt);
        }
    }
    if profile.len() < 2 {
        return false;
    }
    let (a0, a_span) = compute_angular_span(&angles);
    let segs_u = ((a_span / std::f32::consts::TAU) * 28.0)
        .round()
        .clamp(6.0, 28.0) as usize;
    let nv = profile.len().min(20);
    let step = (profile.len() - 1) as f32 / (nv - 1) as f32;
    let sampled_prof: Vec<(f32, f32)> = (0..nv)
        .map(|i| profile[((i as f32 * step).round() as usize).min(profile.len() - 1)])
        .collect();
    let base = mesh.positions.len() as u32;
    for &(r, z) in &sampled_prof {
        for iu in 0..=segs_u {
            let ang = a0 + a_span * (iu as f32 / segs_u as f32);
            let (sa, ca) = ang.sin_cos();
            let rad_dir = add3(scale3(ax_x, ca), scale3(ax_y, sa));
            mesh.positions
                .push(add3(add3(origin, scale3(rad_dir, r)), scale3(ax_z, z)));
            mesh.colors.push(rgb);
        }
    }
    emit_grid_indices(base, segs_u, nv - 1, same_sense, &mut mesh.indices);
    true
}

fn compute_angular_span(angles: &[f32]) -> (f32, f32) {
    if angles.is_empty() {
        return (0.0, std::f32::consts::TAU);
    }
    let mut sorted: Vec<f32> = angles
        .iter()
        .map(|&a| a.rem_euclid(std::f32::consts::TAU))
        .collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut max_gap = 0.0f32;
    let mut gap_end = 0.0f32;
    for i in 0..sorted.len() {
        let a = sorted[i];
        let b = if i + 1 < sorted.len() {
            sorted[i + 1]
        } else {
            sorted[0] + std::f32::consts::TAU
        };
        let gap = b - a;
        if gap > max_gap {
            max_gap = gap;
            gap_end = if i + 1 < sorted.len() {
                sorted[i + 1]
            } else {
                sorted[0]
            };
        }
    }
    if max_gap < 0.35 {
        (0.0, std::f32::consts::TAU)
    } else {
        (gap_end, (std::f32::consts::TAU - max_gap).max(0.1))
    }
}

fn emit_grid_indices(
    base: u32,
    segs_u: usize,
    segs_v: usize,
    same_sense: bool,
    out_idx: &mut Vec<u32>,
) {
    let row_stride = (segs_u + 1) as u32;
    for iv in 0..segs_v as u32 {
        for iu in 0..segs_u as u32 {
            if out_idx.len() / 3 >= MAX_STEP_TRIS {
                return;
            }
            let a = base + iv * row_stride + iu;
            let b = a + 1;
            let c = a + row_stride;
            let d = c + 1;
            if same_sense {
                out_idx.extend_from_slice(&[a, b, d, a, d, c]);
            } else {
                out_idx.extend_from_slice(&[a, d, b, a, c, d]);
            }
        }
    }
}

fn signed_area_2d(poly: &[[f32; 2]]) -> f32 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut a = 0.0f32;
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        a += p[0] * q[1] - q[0] * p[1];
    }
    a * 0.5
}

fn ear_clip_triangulate(poly: &[[f32; 2]]) -> Vec<[usize; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }
    let mut rem: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0usize;
    let max_iters = (n * n + 16).min(250_000);

    while rem.len() > 3 && guard < max_iters {
        guard += 1;
        let m = rem.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = rem[(i + m - 1) % m];
            let curr = rem[i];
            let next = rem[(i + 1) % m];
            let (a, b, c) = (poly[prev], poly[curr], poly[next]);
            if cross_2d(a, b, c) <= 1e-7 {
                continue;
            }
            let mut has_inside = false;
            for &other in &rem {
                if other == prev || other == curr || other == next {
                    continue;
                }
                if point_in_tri_2d(poly[other], a, b, c) {
                    has_inside = true;
                    break;
                }
            }
            if !has_inside {
                out.push([prev, curr, next]);
                rem.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            out.push([rem[0], rem[1], rem[2]]);
            rem.remove(1);
        }
    }
    if rem.len() == 3 {
        out.push([rem[0], rem[1], rem[2]]);
    }
    out
}

#[inline]
fn cross_2d(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
#[inline]
fn point_in_tri_2d(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    cross_2d(a, b, p) >= -1e-6 && cross_2d(b, c, p) >= -1e-6 && cross_2d(c, a, p) >= -1e-6
}

fn compute_best_fit_plane(pts: &[[f32; 3]]) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
    let n = pts.len().max(1) as f32;
    let mut origin = [0.0f32; 3];
    for &p in pts {
        origin[0] += p[0];
        origin[1] += p[1];
        origin[2] += p[2];
    }
    origin = [origin[0] / n, origin[1] / n, origin[2] / n];
    let mut norm = [0.0f32; 3];
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        norm[0] += (a[1] - b[1]) * (a[2] + b[2]);
        norm[1] += (a[2] - b[2]) * (a[0] + b[0]);
        norm[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let ax_z = if len3(norm) > 1e-6 {
        normalize3(norm)
    } else {
        [0.0, 0.0, 1.0]
    };
    let (ax_x, ax_y) = build_orthonormal_basis(ax_z, None);
    (origin, ax_x, ax_y, ax_z)
}

fn build_orthonormal_basis(z: [f32; 3], hint_x: Option<[f32; 3]>) -> ([f32; 3], [f32; 3]) {
    let ax_z = normalize3(z);
    let candidate = hint_x.unwrap_or_else(|| {
        if ax_z[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        }
    });
    let proj = sub3(candidate, scale3(ax_z, dot3(candidate, ax_z)));
    let ax_x = if len3(proj) > 1e-5 {
        normalize3(proj)
    } else {
        let alt = if ax_z[1].abs() < 0.9 {
            [0.0, 1.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        normalize3(cross3(ax_z, alt))
    };
    let ax_y = normalize3(cross3(ax_z, ax_x));
    (ax_x, ax_y)
}

#[inline]
fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
fn scale3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
#[inline]
fn neg3(a: [f32; 3]) -> [f32; 3] {
    [-a[0], -a[1], -a[2]]
}
#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
#[inline]
fn len3(a: [f32; 3]) -> f32 {
    dot3(a, a).sqrt()
}
#[inline]
fn normalize3(a: [f32; 3]) -> [f32; 3] {
    let l = len3(a);
    if l > 1e-7 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}
fn finite3(p: [f32; 3]) -> bool {
    p[0].is_finite() && p[1].is_finite() && p[2].is_finite()
}

// ============================================================================
// WIREFRAME FALLBACKS (STEP / IGES / DXF)
// ============================================================================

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
        let p1 = vert_to_pt
            .get(&v1)
            .and_then(|pid| points.get(pid))
            .or_else(|| points.get(&v1));
        let p2 = vert_to_pt
            .get(&v2)
            .and_then(|pid| points.get(pid))
            .or_else(|| points.get(&v2));
        if let (Some(&a), Some(&b)) = (p1, p2) {
            edges.push(([a[0], a[2], -a[1]], [b[0], b[2], -b[1]]));
            if edges.len() >= MAX_EDGES {
                break;
            }
        }
    }
    if edges.len() < MAX_EDGES {
        for poly in polyline_refs {
            for win in poly.windows(2) {
                if let (Some(&a), Some(&b)) = (points.get(&win[0]), points.get(&win[1])) {
                    edges.push(([a[0], a[2], -a[1]], [b[0], b[2], -b[1]]));
                    if edges.len() >= MAX_EDGES {
                        break;
                    }
                }
            }
        }
    }

    let all_pts: Vec<[f32; 3]> = points.into_values().map(|p| [p[0], p[2], -p[1]]).collect();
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
                let mut end = if ent == "ARC" {
                    a1.to_radians()
                } else {
                    std::f32::consts::TAU
                };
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
            flush_ent(
                &cur_ent,
                p1,
                p2,
                radius,
                a0,
                a1,
                &mut lw_pts,
                lw_closed,
                &mut edges,
                &mut points,
            );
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
    flush_ent(
        &cur_ent,
        p1,
        p2,
        radius,
        a0,
        a1,
        &mut lw_pts,
        lw_closed,
        &mut edges,
        &mut points,
    );
    (edges, points)
}

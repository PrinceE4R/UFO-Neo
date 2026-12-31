use crate::detector::Model3DKind;
use crate::viewers::model3d_decode::{
    decode_gltf, decode_obj, decode_stl, LoadedModel3D, Material3D, PrimitiveMode3D, SubMesh,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Master entry point for all Section 5 (3MF/AMF/OFF/VRM/DirectX) & Section 6 (CAD/BIM/CAM) formats.
/// Implements a dual-tier OCCT + Solidcore-inspired pipeline:
///   Tier 1: Native OCCT / FreeCAD / PythonOCC / Gmsh / OpenSCAD / ODA / Assimp bridge (SHA-256 cached)
///   Tier 2: Built-in Pure-Rust Solidcore-inspired B-Rep tessellator & CAD/BIM/CAM engine (100% offline)
pub fn decode_cad_file(
    path: &Path,
    bytes: &[u8],
    kind: Model3DKind,
    nearby_textures: &[PathBuf],
) -> Result<LoadedModel3D, String> {
    match kind {
        Model3DKind::Vrm => decode_gltf(path, bytes, kind, nearby_textures),
        Model3DKind::ThreeMf => decode_3mf(bytes),
        Model3DKind::Amf => decode_amf(bytes),
        Model3DKind::Off => decode_off(bytes),
        Model3DKind::Gcode => decode_gcode(bytes),
        Model3DKind::Dxf => decode_dxf(bytes),
        Model3DKind::Step => decode_step_with_algo(path, bytes, false, nearby_textures),
        Model3DKind::Iges => {
            if let Some(mut m) = try_native_occt_brepmesh(path, kind, 1) {
                add_crease_edges_if_missing(&mut m, 28.0);
                return Ok(m);
            }
            if let Some(mut m) = try_occt_external_bridge(path, kind, nearby_textures) {
                add_crease_edges_if_missing(&mut m, 28.0);
                return Ok(m);
            }
            decode_iges_brep(bytes)
        }
        Model3DKind::Brep => {
            if let Some(mut m) = try_native_occt_brepmesh(path, kind, 2) {
                add_crease_edges_if_missing(&mut m, 28.0);
                return Ok(m);
            }
            if let Some(mut m) = try_occt_external_bridge(path, kind, nearby_textures) {
                add_crease_edges_if_missing(&mut m, 28.0);
                return Ok(m);
            }
            decode_occt_brep(bytes, "OpenCASCADE B-Rep")
        }
        Model3DKind::FreeCad => {
            if let Some(mut m) = try_occt_external_bridge(path, kind, nearby_textures) {
                add_crease_edges_if_missing(&mut m, 28.0);
                return Ok(m);
            }
            decode_freecad_fcstd(bytes)
        }
        Model3DKind::Ifc => {
            if let Some(mut m) = try_occt_external_bridge(path, kind, nearby_textures) {
                add_crease_edges_if_missing(&mut m, 28.0);
                return Ok(m);
            }
            decode_ifc_bim(bytes)
        }
        Model3DKind::Dwg => decode_dwg(path, bytes, nearby_textures),
        Model3DKind::OpenScad => decode_openscad(path, bytes, nearby_textures),
        Model3DKind::CadNative => decode_cad_native(path, bytes, nearby_textures),
        _ => Err("Unsupported CAD format".into()),
    }
}

// ============================================================================
// TIER 1: NATIVE OCCT / FREECAD / PYTHONOCC / GMSH / OPENSCAD / ASSIMP BRIDGE
// ============================================================================

fn cad_cache_path(src: &Path, out_ext: &str) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(src.to_string_lossy().as_bytes());
    if let Ok(md) = std::fs::metadata(src) {
        hasher.update(md.len().to_le_bytes());
        if let Ok(mt) = md.modified() {
            if let Ok(dur) = mt.duration_since(std::time::UNIX_EPOCH) {
                hasher.update(dur.as_secs().to_le_bytes());
            }
        }
    }
    let hex: String = hasher
        .finalize()
        .iter()
        .take(12)
        .map(|b| format!("{:02x}", b))
        .collect();
    let dir = std::env::temp_dir().join("ufo-neo-cad-cache");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{}.{}", hex, out_ext))
}

#[cfg(ufo_has_occt)]
#[repr(C)]
struct UfoOcctMesh {
    positions: *mut f32,
    normals: *mut f32,
    indices: *mut u32,
    vertex_count: u32,
    index_count: u32,
    face_count: u32,
    status: i32,
}

#[cfg(ufo_has_occt)]
extern "C" {
    fn ufo_occt_tessellate_file(
        filepath: *const std::os::raw::c_char,
        format_kind: i32,
        linear_deflection: f64,
        angular_deflection: f64,
    ) -> UfoOcctMesh;
    fn ufo_occt_free_mesh(mesh: *mut UfoOcctMesh);
}

#[allow(unused_variables)]
fn try_native_occt_brepmesh(
    path: &Path,
    kind: Model3DKind,
    format_kind: i32,
) -> Option<LoadedModel3D> {
    #[cfg(ufo_has_occt)]
    {
        let c_path = std::ffi::CString::new(path.to_string_lossy().as_bytes()).ok()?;
        let mut raw = unsafe { ufo_occt_tessellate_file(c_path.as_ptr(), format_kind, 0.0, 0.35) };
        if raw.status != 0 || raw.vertex_count == 0 || raw.index_count == 0 {
            unsafe { ufo_occt_free_mesh(&mut raw) };
            return None;
        }
        let v_cnt = raw.vertex_count as usize;
        let i_cnt = raw.index_count as usize;
        let face_cnt = raw.face_count;
        let pos_slice = unsafe { std::slice::from_raw_parts(raw.positions, v_cnt * 3) };
        let nrm_slice = unsafe { std::slice::from_raw_parts(raw.normals, v_cnt * 3) };
        let idx_slice = unsafe { std::slice::from_raw_parts(raw.indices, i_cnt) };

        let mut positions = Vec::with_capacity(v_cnt);
        let mut normals = Vec::with_capacity(v_cnt);
        for v in 0..v_cnt {
            positions.push([pos_slice[v * 3], pos_slice[v * 3 + 1], pos_slice[v * 3 + 2]]);
            normals.push([nrm_slice[v * 3], nrm_slice[v * 3 + 1], nrm_slice[v * 3 + 2]]);
        }
        let indices = idx_slice.to_vec();
        unsafe { ufo_occt_free_mesh(&mut raw) };

        let mut model = LoadedModel3D {
            kind,
            format_label: format!("{} (Native OCCT BRepMesh)", kind.short_badge()),
            meshes: vec![SubMesh {
                name: "OCCT BRepMesh_IncrementalMesh".into(),
                positions,
                normals,
                indices,
                has_authored_normals: true,
                ..Default::default()
            }],
            materials: vec![Material3D {
                name: "CAD Solid".into(),
                base_color: [0.76, 0.79, 0.84, 1.0],
                metallic: 0.25,
                roughness: 0.42,
                ..Default::default()
            }],
            extra_notes: vec![
                ("CAD KERNEL".into(), "Native C++ OpenCASCADE BRepMesh_IncrementalMesh".into()),
                ("B-REP FACES".into(), face_cnt.to_string()),
            ],
            ..Default::default()
        };
        model.finalize_stats();
        return Some(model);
    }
    #[cfg(not(ufo_has_occt))]
    {
        None
    }
}

fn silent_cmd(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn find_tool(candidates: &[&str]) -> Option<PathBuf> {
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
        #[cfg(target_os = "windows")]
        let probe = silent_cmd("where").arg(c).output();
        #[cfg(not(target_os = "windows"))]
        let probe = silent_cmd("which").arg(c).output();
        if let Ok(out) = probe {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                if let Some(first) = s.lines().next() {
                    let trimmed = first.trim();
                    if !trimmed.is_empty() {
                        return Some(PathBuf::from(trimmed));
                    }
                }
            }
        }
    }
    None
}

fn try_occt_external_bridge(
    path: &Path,
    kind: Model3DKind,
    nearby: &[PathBuf],
) -> Option<LoadedModel3D> {
    // Check cached analytical-normal OBJ, GLB, or STL first
    let cached_obj = cad_cache_path(path, "obj");
    if cached_obj.is_file() {
        if let Ok(b) = std::fs::read(&cached_obj) {
            if let Ok(mut m) = decode_obj(&cached_obj, &b, nearby) {
                m.kind = kind;
                m.format_label = format!("{} (OCCT Cached)", kind.short_badge());
                m.extra_notes
                    .push(("CAD KERNEL".into(), "OpenCASCADE BRepMesh + Analytical Normals (Cached)".into()));
                return Some(m);
            }
        }
    }
    let cached_glb = cad_cache_path(path, "glb");
    if cached_glb.is_file() {
        if let Ok(b) = std::fs::read(&cached_glb) {
            if let Ok(mut m) = decode_gltf(&cached_glb, &b, kind, nearby) {
                m.format_label = format!("{} (OCCT Cached)", kind.short_badge());
                m.extra_notes
                    .push(("CAD KERNEL".into(), "OpenCASCADE (Cached Mesh)".into()));
                return Some(m);
            }
        }
    }
    let cached_stl = cad_cache_path(path, "stl");
    if cached_stl.is_file() {
        if let Ok(b) = std::fs::read(&cached_stl) {
            if let Ok(mut m) = decode_stl(&b) {
                m.kind = kind;
                m.format_label = format!("{} (OCCT Cached)", kind.short_badge());
                m.extra_notes
                    .push(("CAD KERNEL".into(), "OpenCASCADE (Cached STL)".into()));
                return Some(m);
            }
        }
    }

    // 1. Optional FreeCADCmd if already installed
    if let Some(fc) = find_tool(&[
        "freecadcmd",
        "FreeCADCmd",
        r"C:\Program Files\FreeCAD 1.1\bin\FreeCADCmd.exe",
        r"C:\Program Files\FreeCAD 1.0\bin\FreeCADCmd.exe",
        r"C:\Program Files\FreeCAD 0.21\bin\FreeCADCmd.exe",
        r"C:\Program Files\FreeCAD 0.20\bin\FreeCADCmd.exe",
        "/usr/bin/freecadcmd",
        "/Applications/FreeCAD.app/Contents/Resources/bin/freecadcmd",
    ]) {
        let py_script = format!(
            "import FreeCAD, Part, MeshPart\n\
             s = Part.Shape()\n\
             s.read(r'{}')\n\
             m = MeshPart.meshFromShape(Shape=s, LinearDeflection=0.1, AngularDeflection=0.35, Relative=True)\n\
             m.write(r'{}')\n",
            path.display(),
            cached_stl.display()
        );
        let script_path = cad_cache_path(path, "py");
        if std::fs::write(&script_path, py_script).is_ok() {
            let status = silent_cmd(fc).arg(&script_path).output();
            let _ = std::fs::remove_file(&script_path);
            if status.is_ok() && cached_stl.is_file() {
                if let Ok(b) = std::fs::read(&cached_stl) {
                    if let Ok(mut m) = decode_stl(&b) {
                        m.kind = kind;
                        m.format_label = format!("{} (FreeCAD / OCCT)", kind.short_badge());
                        m.extra_notes.push((
                            "CAD KERNEL".into(),
                            "OpenCASCADE BRepMesh (FreeCAD)".into(),
                        ));
                        return Some(m);
                    }
                }
            }
        }
    }

    // 2. Optional system Python OCP / CadQuery / trimesh if installed
    if let Some(sys_py) = find_tool(&["python3", "python", "py"]) {
        let py_code = format!(
            "import sys, math\n\
src = r'{src}'\n\
dst_obj = r'{dst_obj}'\n\
dst_glb = r'{dst_glb}'\n\
dst_stl = r'{dst_stl}'\n\
try:\n\
    from OCP.STEPControl import STEPControl_Reader\n\
    from OCP.IGESControl import IGESControl_Reader\n\
    from OCP.IFSelect import IFSelect_RetDone\n\
    from OCP.BRepTools import BRepTools\n\
    from OCP.BRep import BRep_Builder, BRep_Tool\n\
    from OCP.TopoDS import TopoDS, TopoDS_Shape\n\
    from OCP.TopExp import TopExp_Explorer\n\
    from OCP.TopAbs import TopAbs_FACE, TopAbs_REVERSED\n\
    from OCP.TopLoc import TopLoc_Location\n\
    from OCP.BRepMesh import BRepMesh_IncrementalMesh\n\
    from OCP.BRepGProp import BRepGProp_Face\n\
    from OCP.BRepBndLib import BRepBndLib\n\
    from OCP.Bnd import Bnd_Box\n\
    from OCP.gp import gp_Pnt, gp_Vec\n\
    low = src.lower()\n\
    if low.endswith(('.step', '.stp')):\n\
        r = STEPControl_Reader()\n\
        if r.ReadFile(src) != IFSelect_RetDone: raise RuntimeError('read')\n\
        r.TransferRoots(); shp = r.OneShape()\n\
    elif low.endswith(('.iges', '.igs')):\n\
        r = IGESControl_Reader()\n\
        if r.ReadFile(src) != IFSelect_RetDone: raise RuntimeError('read')\n\
        r.TransferRoots(); shp = r.OneShape()\n\
    else:\n\
        shp = TopoDS_Shape(); BRepTools.Read_s(shp, src, BRep_Builder())\n\
    bbox = Bnd_Box(); BRepBndLib.Add_s(shp, bbox)\n\
    xmin, ymin, zmin, xmax, ymax, zmax = bbox.Get()\n\
    diag = math.sqrt((xmax-xmin)**2 + (ymax-ymin)**2 + (zmax-zmin)**2)\n\
    lin_def = max(diag * 0.0012, 1e-4)\n\
    BRepTools.Clean_s(shp)\n\
    mesher = BRepMesh_IncrementalMesh(shp, lin_def, False, 0.25, True)\n\
    if not mesher.IsDone():\n\
        try: mesher.Perform()\n\
        except Exception: pass\n\
    lines = []\n\
    v_off = 0\n\
    exp = TopExp_Explorer(shp, TopAbs_FACE)\n\
    while exp.More():\n\
        face = TopoDS.Face_s(exp.Current())\n\
        loc = TopLoc_Location()\n\
        tri = BRep_Tool.Triangulation_s(face, loc)\n\
        if tri is not None and tri.NbNodes() > 0 and tri.NbTriangles() > 0:\n\
            trsf = loc.Transformation()\n\
            rev = (face.Orientation() == TopAbs_REVERSED)\n\
            has_uv = tri.HasUVNodes()\n\
            gprop = BRepGProp_Face(face)\n\
            p_ev = gp_Pnt(); n_ev = gp_Vec()\n\
            nb_n = tri.NbNodes()\n\
            for i in range(1, nb_n + 1):\n\
                pt = tri.Node(i).Transformed(trsf)\n\
                lines.append(f'v {{pt.X():.6f}} {{pt.Y():.6f}} {{pt.Z():.6f}}\\n')\n\
                nx, ny, nz = 0.0, 1.0, 0.0\n\
                if has_uv:\n\
                    try:\n\
                        uv = tri.UVNode(i)\n\
                        gprop.Normal(uv.X(), uv.Y(), p_ev, n_ev)\n\
                        nl = n_ev.Magnitude()\n\
                        if nl > 1e-10: nx, ny, nz = n_ev.X()/nl, n_ev.Y()/nl, n_ev.Z()/nl\n\
                    except Exception: pass\n\
                lines.append(f'vn {{nx:.5f}} {{ny:.5f}} {{nz:.5f}}\\n')\n\
            for t in range(1, tri.NbTriangles() + 1):\n\
                n1, n2, n3 = tri.Triangle(t).Get()\n\
                i0 = v_off + n1\n\
                i1 = v_off + (n3 if rev else n2)\n\
                i2 = v_off + (n2 if rev else n3)\n\
                lines.append(f'f {{i0}}//{{i0}} {{i1}}//{{i1}} {{i2}}//{{i2}}\\n')\n\
            v_off += nb_n\n\
        exp.Next()\n\
    if v_off > 0:\n\
        with open(dst_obj, 'w') as f_out: f_out.writelines(lines)\n\
        sys.exit(0)\n\
except Exception:\n\
    pass\n\
try:\n\
    import cadquery as cq\n\
    obj = cq.importers.importStep(src)\n\
    cq.exporters.export(obj, dst_stl, tolerance=0.05, angularTolerance=0.2)\n\
    sys.exit(0)\n\
except Exception:\n\
    pass\n\
try:\n\
    import trimesh\n\
    sc = trimesh.load(src)\n\
    sc.export(dst_glb)\n\
    sys.exit(0)\n\
except Exception:\n\
    sys.exit(1)\n",
            src = path.display(),
            dst_obj = cached_obj.display(),
            dst_glb = cached_glb.display(),
            dst_stl = cached_stl.display(),
        );
        let script_path = cad_cache_path(path, "ocp.py");
        if std::fs::write(&script_path, &py_code).is_ok() {
            let run = silent_cmd(&sys_py).arg(&script_path).output();
            let _ = std::fs::remove_file(&script_path);
            if let Ok(out) = run {
                if out.status.success() {
                    if cached_obj.is_file() {
                        if let Ok(b) = std::fs::read(&cached_obj) {
                            if let Ok(mut m) = decode_obj(&cached_obj, &b, nearby) {
                                m.kind = kind;
                                m.format_label = format!("{} (OCCT / OCP)", kind.short_badge());
                                m.extra_notes.push(("CAD KERNEL".into(), "OpenCASCADE BRepMesh (Python OCP)".into()));
                                return Some(m);
                            }
                        }
                    }
                    if cached_glb.is_file() {
                        if let Ok(b) = std::fs::read(&cached_glb) {
                            if let Ok(mut m) = decode_gltf(&cached_glb, &b, kind, nearby) {
                                m.format_label = format!("{} (OCCT / Cascadio)", kind.short_badge());
                                m.extra_notes.push(("CAD KERNEL".into(), "OpenCASCADE / Cascadio".into()));
                                return Some(m);
                            }
                        }
                    }
                    if cached_stl.is_file() {
                        if let Ok(b) = std::fs::read(&cached_stl) {
                            if let Ok(mut m) = decode_stl(&b) {
                                m.kind = kind;
                                m.format_label = format!("{} (OCCT / CadQuery)", kind.short_badge());
                                m.extra_notes.push(("CAD KERNEL".into(), "OpenCASCADE / CadQuery".into()));
                                return Some(m);
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Try Gmsh (ships OpenCASCADE geometry kernel!)
    if matches!(kind, Model3DKind::Step | Model3DKind::Iges | Model3DKind::Brep) {
        if let Some(gmsh) = find_tool(&["gmsh", r"C:\Program Files\gmsh\gmsh.exe", "/usr/bin/gmsh"]) {
            if let Ok(out) = silent_cmd(gmsh)
                .args([
                    path.to_string_lossy().as_ref(),
                    "-2",
                    "-format",
                    "stl",
                    "-o",
                    cached_stl.to_string_lossy().as_ref(),
                ])
                .output()
            {
                if out.status.success() && cached_stl.is_file() {
                    if let Ok(b) = std::fs::read(&cached_stl) {
                        if let Ok(mut m) = decode_stl(&b) {
                            m.kind = kind;
                            m.format_label = format!("{} (Gmsh / OCCT)", kind.short_badge());
                            m.extra_notes
                                .push(("CAD KERNEL".into(), "OpenCASCADE (Gmsh)".into()));
                            return Some(m);
                        }
                    }
                }
            }
        }
    }

    // 4. Try Assimp CLI for generic CAD/3D exchange
    if let Some(assimp) = find_tool(&["assimp", r"C:\Program Files\Assimp\bin\assimp.exe"]) {
        if let Ok(out) = Command::new(assimp)
            .args([
                "export",
                path.to_string_lossy().as_ref(),
                cached_glb.to_string_lossy().as_ref(),
            ])
            .output()
        {
            if out.status.success() && cached_glb.is_file() {
                if let Ok(b) = std::fs::read(&cached_glb) {
                    if let Ok(mut m) = decode_gltf(&cached_glb, &b, kind, nearby) {
                        m.format_label = format!("{} (Assimp)", kind.short_badge());
                        return Some(m);
                    }
                }
            }
        }
    }

    None
}

// ============================================================================
// SOLIDCORE / OCCT CREASE & FEATURE EDGE EXTRACTOR
// ============================================================================

/// Extracts sharp dihedral crease edges (> `angle_deg` degrees) + boundary edges from triangle
/// meshes and appends a crisp Solidcore/OCCT-style `PrimitiveMode3D::Lines` overlay sub-mesh.
pub fn add_crease_edges_if_missing(model: &mut LoadedModel3D, angle_deg: f32) {
    if model
        .meshes
        .iter()
        .any(|m| m.primitive_mode == PrimitiveMode3D::Lines && !m.positions.is_empty())
    {
        return;
    }
    let cos_thresh = angle_deg.to_radians().cos();
    let mut edge_positions: Vec<[f32; 3]> = Vec::new();
    let mut edge_indices: Vec<u32> = Vec::new();
    let mut edge_colors: Vec<[u8; 4]> = Vec::new();

    for mesh in &model.meshes {
        if mesh.primitive_mode != PrimitiveMode3D::Triangles || mesh.indices.len() < 3 {
            continue;
        }
        // Quantize vertex positions so coincident split vertices share edges
        let quant = |p: [f32; 3]| -> (i32, i32, i32) {
            (
                (p[0] * 1000.0).round() as i32,
                (p[1] * 1000.0).round() as i32,
                (p[2] * 1000.0).round() as i32,
            )
        };
        let mut edge_normals: HashMap<((i32, i32, i32), (i32, i32, i32)), ([f32; 3], [f32; 3], [f32; 3], u8)> =
            HashMap::new();

        for tri in mesh.indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() || i2 >= mesh.positions.len() {
                continue;
            }
            let p0 = mesh.positions[i0];
            let p1 = mesh.positions[i1];
            let p2 = mesh.positions[i2];
            let n = normalize3(cross3(sub3(p1, p0), sub3(p2, p0)));
            if len3(n) < 1e-6 {
                continue;
            }
            for (a, b) in [(p0, p1), (p1, p2), (p2, p0)] {
                let qa = quant(a);
                let qb = quant(b);
                let key = if qa <= qb { (qa, qb) } else { (qb, qa) };
                edge_normals
                    .entry(key)
                    .and_modify(|e| {
                        let dot = dot3(e.0, n);
                        if dot < cos_thresh {
                            e.3 = 2; // sharp crease!
                        } else if e.3 == 1 {
                            e.3 = 0; // smooth internal edge
                        }
                    })
                    .or_insert((n, a, b, 1));
            }
        }

        for (_, (_, a, b, state)) in edge_normals {
            if state >= 1 {
                let base = edge_positions.len() as u32;
                edge_positions.push(a);
                edge_positions.push(b);
                edge_indices.push(base);
                edge_indices.push(base + 1);
                // Crisp dark slate/charcoal CAD feature edge (Solidcore style)
                edge_colors.push([28, 32, 38, 255]);
                edge_colors.push([28, 32, 38, 255]);
            }
        }
    }

    if !edge_positions.is_empty() {
        model.meshes.push(SubMesh {
            name: "B-Rep Feature Edges".into(),
            primitive_mode: PrimitiveMode3D::Lines,
            positions: edge_positions,
            colors: edge_colors,
            indices: edge_indices,
            ..Default::default()
        });
    }
}

// ============================================================================
// TIER 2A: PURE-RUST SOLIDCORE-INSPIRED STEP (ISO-10303-21) B-REP ENGINE
// ============================================================================

#[derive(Clone, Debug)]
struct StepEntity {
    name: String,
    args: Vec<String>,
}

/// Convert a CAD Z-up model (+Z up, -Y front, +X right) into Viewport Y-up (+Y up, +Z front, +X right).
pub(crate) fn rotate_cad_z_up_to_y_up(model: &mut LoadedModel3D) {
    for mesh in &mut model.meshes {
        for p in &mut mesh.positions {
            let (x, y, z) = (p[0], p[1], p[2]);
            *p = [x, z, -y];
        }
        for n in &mut mesh.normals {
            let (x, y, z) = (n[0], n[1], n[2]);
            *n = [x, z, -y];
        }
        for n in &mut mesh.corner_normals {
            let (x, y, z) = (n[0], n[1], n[2]);
            *n = [x, z, -y];
        }
    }
    model.finalize_stats();
}

/// Decode a STEP file using either:
/// - `model_based == false` (**Surface Based**): high-res per-surface trimmed NURBS + seam edges
/// - `model_based == true` (**Model Based**): Clonephaze STEP Importer style closed welded triangular mesh
///   with full AP214/AP242 RGBA color & transparency support.
pub(crate) fn decode_step_with_algo(
    path: &Path,
    bytes: &[u8],
    model_based: bool,
    nearby_textures: &[PathBuf],
) -> Result<LoadedModel3D, String> {
    if !model_based {
        if let Some(mut m) = try_native_occt_brepmesh(path, Model3DKind::Step, 0) {
            add_crease_edges_if_missing(&mut m, 28.0);
            m.finalize_stats();
            return Ok(m);
        }
        if let Some(mut m) = try_occt_external_bridge(path, Model3DKind::Step, nearby_textures) {
            add_crease_edges_if_missing(&mut m, 28.0);
            rotate_cad_z_up_to_y_up(&mut m);
            return Ok(m);
        }
        let mut m = decode_step_brep(bytes)?;
        rotate_cad_z_up_to_y_up(&mut m);
        return Ok(m);
    }
    let mut m = decode_step_model_based_clonephaze(bytes)?;
    rotate_cad_z_up_to_y_up(&mut m);
    Ok(m)
}

/// Extract STEP AP214/AP242 per-entity RGBA colors INCLUDING transparency (SURFACE_STYLE_TRANSPARENT)
/// and DRAUGHTING_PRE_DEFINED_COLOUR, matching Clonephaze's STEP Importer material pipeline.
fn extract_step_rgba_colors(entities: &HashMap<u32, StepEntity>) -> HashMap<u32, [u8; 4]> {
    let mut colors = extract_step_colors(entities);

    let mut raw_rgb: HashMap<u32, [u8; 3]> = HashMap::new();
    for (&id, ent) in entities {
        match ent.name.as_str() {
            "COLOUR_RGB" if ent.args.len() >= 4 => {
                let r = parse_f32(&ent.args[1]).unwrap_or(0.72).clamp(0.0, 1.0);
                let g = parse_f32(&ent.args[2]).unwrap_or(0.75).clamp(0.0, 1.0);
                let b = parse_f32(&ent.args[3]).unwrap_or(0.80).clamp(0.0, 1.0);
                raw_rgb.insert(id, [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]);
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

    let mut transp_map: HashMap<u32, f32> = HashMap::new();
    for (&id, ent) in entities {
        if ent.name == "SURFACE_STYLE_TRANSPARENT" && !ent.args.is_empty() {
            if let Some(t) = parse_f32(&ent.args[0]) {
                transp_map.insert(id, t.clamp(0.0, 0.95));
            }
        }
    }

    let mut style_rgba: HashMap<u32, [u8; 4]> = HashMap::new();
    for (&id, ent) in entities {
        if ent.name == "SURFACE_SIDE_STYLE" && ent.args.len() >= 2 {
            let mut rgb: Option<[u8; 3]> = None;
            let mut alpha: u8 = 255;
            let mut stack = parse_ref_list(&ent.args[1]);
            let mut visited = 0usize;
            while let Some(cur) = stack.pop() {
                if visited > 64 {
                    break;
                }
                visited += 1;
                if let Some(&c) = raw_rgb.get(&cur) {
                    rgb = Some(c);
                }
                if let Some(&t) = transp_map.get(&cur) {
                    alpha = ((1.0 - t) * 255.0).clamp(24.0, 255.0) as u8;
                }
                if let Some(ce) = entities.get(&cur) {
                    for arg in &ce.args {
                        for r in parse_ref_list(arg) {
                            stack.push(r);
                        }
                    }
                }
            }
            if let Some(c) = rgb {
                style_rgba.insert(id, [c[0], c[1], c[2], alpha]);
            }
        }
    }

    for ent in entities.values() {
        if (ent.name == "STYLED_ITEM" || ent.name == "OVER_RIDING_STYLED_ITEM") && ent.args.len() >= 3 {
            let target_id = match parse_ref(&ent.args[2]) {
                Some(t) => t,
                None => continue,
            };
            let mut stack = parse_ref_list(&ent.args[1]);
            let mut visited = 0usize;
            while let Some(cur) = stack.pop() {
                if visited > 64 {
                    break;
                }
                visited += 1;
                if let Some(&rgba) = style_rgba.get(&cur) {
                    colors.insert(target_id, rgba);
                    break;
                }
                if let Some(ce) = entities.get(&cur) {
                    for arg in &ce.args {
                        for r in parse_ref_list(arg) {
                            stack.push(r);
                        }
                    }
                }
            }
        }
    }
    // Propagate parent solid/shell/surface-model RGBA styles down to child faces
    // (preserving any explicit face-level STYLED_ITEM / OVER_RIDING_STYLED_ITEM override!)
    let mut face_parent_colors: HashMap<u32, [u8; 4]> = HashMap::new();
    for (&parent_id, &parent_rgba) in &colors {
        let Some(pent) = entities.get(&parent_id) else { continue };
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
            let mut seen = std::collections::HashSet::new();
            while let Some(cid) = stack.pop() {
                if !seen.insert(cid) {
                    continue;
                }
                if let Some(cent) = entities.get(&cid) {
                    if cent.name == "ADVANCED_FACE" || cent.name == "FACE_SURFACE" {
                        face_parent_colors.entry(cid).or_insert(parent_rgba);
                    } else if matches!(
                        cent.name.as_str(),
                        "CLOSED_SHELL" | "OPEN_SHELL" | "ORIENTED_CLOSED_SHELL" | "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS"
                    ) {
                        for arg in &cent.args {
                            stack.extend(parse_ref_list(arg));
                        }
                    }
                }
            }
        }
    }
    for (fid, rgba) in face_parent_colors {
        colors.entry(fid).or_insert(rgba);
    }

    colors
}

/// Clonephaze STEP Importer style Model-Based converter:
/// Produces a closed, vertex-welded triangular mesh grouped by RGBA material (supporting color + alpha).
fn decode_step_model_based_clonephaze(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let mut out = decode_step_brep(bytes)?;
    let text = String::from_utf8_lossy(bytes);
    let entities = parse_step_entities(&text);
    let rgba_map = extract_step_rgba_colors(&entities);

    let default_rgba = rgba_map
        .values()
        .find(|c| c[3] < 250)
        .or_else(|| rgba_map.values().next())
        .copied()
        .unwrap_or([186, 194, 206, 255]);

    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];
    for m in &out.meshes {
        if m.primitive_mode != PrimitiveMode3D::Triangles {
            continue;
        }
        for &p in &m.positions {
            for k in 0..3 {
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
    }
    let diag = len3(sub3(bmax, bmin)).max(1e-4);
    let weld_eps = (diag * 0.0022).max(1e-4);
    let inv_eps = 1.0 / weld_eps;

    let mut groups: std::collections::BTreeMap<[u8; 4], Vec<([f32; 3], [f32; 3], [f32; 3])>> =
        std::collections::BTreeMap::new();

    for m in &out.meshes {
        if m.primitive_mode != PrimitiveMode3D::Triangles {
            continue;
        }
        for tri in m.indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 >= m.positions.len() || i1 >= m.positions.len() || i2 >= m.positions.len() {
                continue;
            }
            let raw_c = m.colors.get(i0).copied().unwrap_or(default_rgba);
            let key = [
                (raw_c[0] / 8) * 8,
                (raw_c[1] / 8) * 8,
                (raw_c[2] / 8) * 8,
                raw_c[3],
            ];
            groups
                .entry(key)
                .or_default()
                .push((m.positions[i0], m.positions[i1], m.positions[i2]));
        }
    }

    let mut out_meshes = Vec::new();
    let mut out_mats = Vec::new();

    for (gi, (rgba, tris)) in groups.into_iter().enumerate() {
        let mut weld_map: HashMap<(i32, i32, i32), u32> = HashMap::new();
        let mut pos: Vec<[f32; 3]> = Vec::new();
        let mut norm_acc: Vec<[f32; 3]> = Vec::new();
        let mut idx: Vec<u32> = Vec::with_capacity(tris.len() * 3);

        let mut get_or_insert = |pt: [f32; 3]| -> u32 {
            let k = (
                (pt[0] * inv_eps).round() as i32,
                (pt[1] * inv_eps).round() as i32,
                (pt[2] * inv_eps).round() as i32,
            );
            if let Some(&id) = weld_map.get(&k) {
                id
            } else {
                let id = pos.len() as u32;
                pos.push(pt);
                norm_acc.push([0.0, 0.0, 0.0]);
                weld_map.insert(k, id);
                id
            }
        };

        for (p0, p1, p2) in tris {
            let a = get_or_insert(p0);
            let b = get_or_insert(p1);
            let c = get_or_insert(p2);
            if a == b || b == c || c == a {
                continue;
            }
            idx.push(a);
            idx.push(b);
            idx.push(c);
        }
        drop(get_or_insert);

        let mut kept_idx: Vec<u32> = Vec::with_capacity(idx.len());
        for tri in idx.chunks_exact(3) {
            let (a, b, c) = (tri[0], tri[1], tri[2]);
            let fnrm = cross3(
                sub3(pos[b as usize], pos[a as usize]),
                sub3(pos[c as usize], pos[a as usize]),
            );
            if len3(fnrm) < 1e-10 {
                continue;
            }
            for vi in [a, b, c] {
                let acc = &mut norm_acc[vi as usize];
                acc[0] += fnrm[0];
                acc[1] += fnrm[1];
                acc[2] += fnrm[2];
            }
            kept_idx.push(a);
            kept_idx.push(b);
            kept_idx.push(c);
        }
        let idx = kept_idx;

        if idx.is_empty() {
            continue;
        }
        let normals: Vec<[f32; 3]> = norm_acc
            .into_iter()
            .map(|n| {
                let nn = normalize3(n);
                if len3(nn) > 1e-5 { nn } else { [0.0, 1.0, 0.0] }
            })
            .collect();
        // Keep vertex colors white so Material3D::base_color carries exact RGBA without squaring
        let colors = vec![[255, 255, 255, 255]; pos.len()];

        let alpha_f = rgba[3] as f32 / 255.0;
        let alpha_mode = if rgba[3] < 250 {
            crate::viewers::model3d_decode::AlphaMode3D::Blend
        } else {
            crate::viewers::model3d_decode::AlphaMode3D::Opaque
        };
        let mat_idx = out_mats.len();
        out_mats.push(Material3D {
            name: format!("STEP Solid #{}", gi + 1),
            base_color: [
                rgba[0] as f32 / 255.0,
                rgba[1] as f32 / 255.0,
                rgba[2] as f32 / 255.0,
                alpha_f,
            ],
            metallic: 0.12,
            roughness: 0.42,
            alpha_mode,
            double_sided: true,
            ..Material3D::default()
        });

        out_meshes.push(SubMesh {
            name: format!("Closed Solid #{}", gi + 1),
            primitive_mode: PrimitiveMode3D::Triangles,
            positions: pos,
            normals,
            corner_normals: Vec::new(),
            has_authored_normals: true,
            uvs: Vec::new(),
            uvs1: Vec::new(),
            colors,
            indices: idx,
            material_idx: Some(mat_idx),
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            morph_targets: Vec::new(),
            morph_weights: Vec::new(),
            surface_ids: Vec::new(),
        });
    }

    if !out_meshes.is_empty() {
        out.meshes = out_meshes;
        out.materials = out_mats;
    }
    out.format_label = "STEP ISO-10303-21 (Model Based)".into();
    out.extra_notes.push((
        "STEP ALGORITHM".into(),
        "Model Based (Clonephaze Closed Mesh · Color + Alpha)".into(),
    ));
    out.finalize_stats();
    Ok(out)
}

fn decode_step_brep(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let entities = parse_step_entities(&text);
    if entities.is_empty() {
        return Err("No valid ISO-10303-21 STEP entities found".into());
    }

    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Step;
    model.format_label = "STEP ISO-10303-21 B-Rep".into();

    // Extract STEP header metadata (schema, product name, authoring system)
    let mut product_name = String::new();
    for ent in entities.values() {
        if ent.name == "PRODUCT" && ent.args.len() >= 2 {
            let candidate = unquote_step(&ent.args[1]);
            if !candidate.is_empty() {
                product_name = candidate;
                break;
            }
        }
    }
    let schema = if text.contains("AP242") || text.contains("AUTOMOTIVE_DESIGN") {
        "AP214 / AP242"
    } else if text.contains("AP203") || text.contains("CONFIG_CONTROL_DESIGN") {
        "AP203"
    } else {
        "ISO-10303-21"
    };

    // Parse full AP214/AP242 per-face & per-solid RGBA colors + SURFACE_STYLE_TRANSPARENT alpha
    let item_colors = extract_step_rgba_colors(&entities);

    // Neutral white base_color so per-face vertex RGBA renders at exact authored STEP color & alpha
    model.materials.push(Material3D {
        name: "CAD B-Rep Solid".into(),
        base_color: [1.0, 1.0, 1.0, 1.0],
        metallic: 0.20,
        roughness: 0.42,
        double_sided: true,
        ..Default::default()
    });
    model.materials.push(Material3D {
        name: "CAD B-Rep Transparent".into(),
        base_color: [1.0, 1.0, 1.0, 0.99],
        metallic: 0.08,
        roughness: 0.18,
        alpha_mode: crate::viewers::model3d_decode::AlphaMode3D::Blend,
        double_sided: true,
        ..Default::default()
    });

    // Build triangle & B-Rep edge accumulators
    let mut tri_positions: Vec<[f32; 3]> = Vec::new();
    let mut tri_normals: Vec<[f32; 3]> = Vec::new();
    let mut tri_colors: Vec<[u8; 4]> = Vec::new();
    let mut tri_surface_ids: Vec<u32> = Vec::new();
    let mut tri_indices: Vec<u32> = Vec::new();

    let mut edge_positions: Vec<[f32; 3]> = Vec::new();
    let mut edge_colors: Vec<[u8; 4]> = Vec::new();
    let mut edge_indices: Vec<u32> = Vec::new();

    let mut face_count = 0usize;
    let mut edge_count = 0usize;
    let mut solid_count = 0usize;
    let mut surface_stats: HashMap<&'static str, usize> = HashMap::new();

    for ent in entities.values() {
        if matches!(
            ent.name.as_str(),
            "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS" | "FACETED_BREP"
        ) {
            solid_count += 1;
        }
    }

    // 1. Discretize & tessellate every ADVANCED_FACE / FACE_SURFACE using surface-aware B-Rep meshing
    for (&fid, ent) in &entities {
        if ent.name != "ADVANCED_FACE" && ent.name != "FACE_SURFACE" {
            continue;
        }
        face_count += 1;
        // ADVANCED_FACE(name, bounds_list, face_geometry_ref, same_sense)
        if ent.args.len() < 4 {
            continue;
        }
        let bound_ids = parse_ref_list(&ent.args[1]);
        let surf_id = parse_ref(&ent.args[2]);
        let same_sense = ent.args[3].trim() != ".F.";

        let face_col = item_colors
            .get(&fid)
            .or_else(|| surf_id.and_then(|sid| item_colors.get(&sid)))
            .copied()
            .unwrap_or([186, 198, 212, 255]);

        let mut outer_loop: Vec<[f32; 3]> = Vec::new();
        let mut inner_loops: Vec<Vec<[f32; 3]>> = Vec::new();

        for bid in bound_ids {
            if let Some(bent) = entities.get(&bid) {
                if bent.args.len() < 3 {
                    continue;
                }
                let is_outer = bent.name == "FACE_OUTER_BOUND";
                let loop_id = match parse_ref(&bent.args[1]) {
                    Some(id) => id,
                    None => continue,
                };
                let bound_orient = bent.args[2].trim() != ".F.";
                let poly = discretize_step_loop(&entities, loop_id, bound_orient, &mut edge_positions, &mut edge_colors, &mut edge_indices, &mut edge_count);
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

        // Surface-aware tessellation (OCCT / Solidcore approach)
        let mut tessellated = false;
        if let Some(sid) = surf_id {
            if let Some(sent) = entities.get(&sid) {
                match sent.name.as_str() {
                    "PLANE" => {
                        *surface_stats.entry("PLANE").or_insert(0) += 1;
                        if let Some((origin, ax_x, ax_y, mut ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            if !same_sense {
                                ax_z = neg3(ax_z);
                            }
                            if outer_loop.len() >= 3 {
                                tessellate_planar_face_with_holes(
                                    &outer_loop,
                                    &inner_loops,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    face_col,
                                    &mut tri_positions,
                                    &mut tri_normals,
                                    &mut tri_colors,
                                    &mut tri_indices,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "CYLINDRICAL_SURFACE" => {
                        *surface_stats.entry("CYLINDER").or_insert(0) += 1;
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let radius = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            if radius > 1e-6 && !outer_loop.is_empty() {
                                tessellate_cylinder_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    radius,
                                    same_sense,
                                    face_col,
                                    &mut tri_positions,
                                    &mut tri_normals,
                                    &mut tri_colors,
                                    &mut tri_indices,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "CONICAL_SURFACE" => {
                        *surface_stats.entry("CONE").or_insert(0) += 1;
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let radius = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            let semi_angle =
                                sent.args.get(3).and_then(|s| parse_f32(s)).unwrap_or(0.25);
                            if !outer_loop.is_empty() {
                                tessellate_cone_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    radius,
                                    semi_angle,
                                    same_sense,
                                    face_col,
                                    &mut tri_positions,
                                    &mut tri_normals,
                                    &mut tri_colors,
                                    &mut tri_indices,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "SPHERICAL_SURFACE" => {
                        *surface_stats.entry("SPHERE").or_insert(0) += 1;
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let radius = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(1.0);
                            if radius > 1e-6 {
                                tessellate_sphere_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    radius,
                                    same_sense,
                                    face_col,
                                    &mut tri_positions,
                                    &mut tri_normals,
                                    &mut tri_colors,
                                    &mut tri_indices,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "TOROIDAL_SURFACE" => {
                        *surface_stats.entry("TORUS").or_insert(0) += 1;
                        if let Some((origin, ax_x, ax_y, ax_z)) =
                            parse_step_axis2_from_surface(&entities, sent)
                        {
                            let major_r = sent.args.get(2).and_then(|s| parse_f32(s)).unwrap_or(2.0);
                            let minor_r = sent.args.get(3).and_then(|s| parse_f32(s)).unwrap_or(0.5);
                            if major_r > 1e-6 && minor_r > 1e-6 {
                                tessellate_torus_face(
                                    &outer_loop,
                                    origin,
                                    ax_x,
                                    ax_y,
                                    ax_z,
                                    major_r,
                                    minor_r,
                                    same_sense,
                                    face_col,
                                    &mut tri_positions,
                                    &mut tri_normals,
                                    &mut tri_colors,
                                    &mut tri_indices,
                                );
                                tessellated = true;
                            }
                        }
                    }
                    "B_SPLINE_SURFACE_WITH_KNOTS" | "B_SPLINE_SURFACE" | "BEZIER_SURFACE" | "QUASI_UNIFORM_SURFACE" | "UNIFORM_SURFACE" => {
                        *surface_stats.entry("NURBS").or_insert(0) += 1;
                        if tessellate_bspline_surface(
                            &entities,
                            sent,
                            &outer_loop,
                            &inner_loops,
                            same_sense,
                            face_col,
                            &mut tri_positions,
                            &mut tri_normals,
                            &mut tri_colors,
                            &mut tri_indices,
                        ) {
                            tessellated = true;
                        }
                    }
                    "SURFACE_OF_LINEAR_EXTRUSION" => {
                        *surface_stats.entry("EXTRUSION").or_insert(0) += 1;
                        if tessellate_step_extrusion_surface(
                            &entities,
                            sent,
                            &outer_loop,
                            same_sense,
                            face_col,
                            &mut tri_positions,
                            &mut tri_normals,
                            &mut tri_colors,
                            &mut tri_indices,
                        ) {
                            tessellated = true;
                        }
                    }
                    "SURFACE_OF_REVOLUTION" => {
                        *surface_stats.entry("REVOLUTION").or_insert(0) += 1;
                        if tessellate_step_revolution_surface(
                            &entities,
                            sent,
                            &outer_loop,
                            same_sense,
                            face_col,
                            &mut tri_positions,
                            &mut tri_normals,
                            &mut tri_colors,
                            &mut tri_indices,
                        ) {
                            tessellated = true;
                        }
                    }
                    _ => {
                        *surface_stats.entry("OTHER").or_insert(0) += 1;
                    }
                }
            }
        }

        // Robust fallback: project loop onto best-fit plane & ear-clip so no face is ever dropped!
        if !tessellated && outer_loop.len() >= 3 {
            let (origin, ax_x, ax_y, mut ax_z) = compute_best_fit_plane(&outer_loop);
            if !same_sense {
                ax_z = neg3(ax_z);
            }
            tessellate_planar_face_with_holes(
                &outer_loop,
                &inner_loops,
                origin,
                ax_x,
                ax_y,
                ax_z,
                face_col,
                &mut tri_positions,
                &mut tri_normals,
                &mut tri_colors,
                &mut tri_indices,
            );
        }
        // Tag every vertex generated for this CAD face with its unique STEP entity ID
        tri_surface_ids.resize(tri_positions.len(), fid as u32);
    }

    // 2. If the STEP file was a pure wireframe (GEOMETRIC_SET / EDGE_CURVE without ADVANCED_FACE),
    //    discretize all standalone EDGE_CURVE entities so wireframe STEP files render cleanly too!
    if edge_positions.is_empty() {
        for (&eid, ent) in &entities {
            if ent.name == "EDGE_CURVE" {
                let pts = discretize_step_edge_curve(&entities, eid, true);
                push_polyline_edges(&pts, [52, 211, 153, 255], &mut edge_positions, &mut edge_colors, &mut edge_indices);
                edge_count += 1;
            }
        }
    }

    if !tri_positions.is_empty() {
        let has_transparent = tri_colors.iter().any(|c| c[3] < 250);
        if !has_transparent {
            let mut solid_mesh = SubMesh {
                name: if product_name.is_empty() {
                    "STEP B-Rep Solid".into()
                } else {
                    product_name.clone()
                },
                primitive_mode: PrimitiveMode3D::Triangles,
                positions: tri_positions,
                normals: tri_normals,
                has_authored_normals: true,
                colors: tri_colors,
                surface_ids: tri_surface_ids,
                indices: tri_indices,
                material_idx: Some(0),
                ..Default::default()
            };
            solid_mesh.ensure_normals();
            model.meshes.push(solid_mesh);
        } else {
            // Split opaque vs transparent faces into separate passes so glass/translucent CAD parts alpha-blend properly!
            let mut op_pos = Vec::new();
            let mut op_nrm = Vec::new();
            let mut op_col = Vec::new();
            let mut op_sid = Vec::new();
            let mut op_idx = Vec::new();
            let mut tr_pos = Vec::new();
            let mut tr_nrm = Vec::new();
            let mut tr_col = Vec::new();
            let mut tr_sid = Vec::new();
            let mut tr_idx = Vec::new();

            for tri in tri_indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 >= tri_positions.len() || i1 >= tri_positions.len() || i2 >= tri_positions.len() {
                    continue;
                }
                let is_tr = tri_colors.get(i0).map_or(false, |c| c[3] < 250);
                let (dp, dn, dc, ds, di) = if is_tr {
                    (&mut tr_pos, &mut tr_nrm, &mut tr_col, &mut tr_sid, &mut tr_idx)
                } else {
                    (&mut op_pos, &mut op_nrm, &mut op_col, &mut op_sid, &mut op_idx)
                };
                let b = dp.len() as u32;
                for vi in [i0, i1, i2] {
                    dp.push(tri_positions[vi]);
                    dn.push(tri_normals.get(vi).copied().unwrap_or([0.0, 1.0, 0.0]));
                    dc.push(tri_colors.get(vi).copied().unwrap_or([186, 198, 212, 255]));
                    ds.push(tri_surface_ids.get(vi).copied().unwrap_or(0));
                }
                di.push(b);
                di.push(b + 1);
                di.push(b + 2);
            }

            if !op_idx.is_empty() {
                let mut m_op = SubMesh {
                    name: if product_name.is_empty() {
                        "STEP B-Rep Solid".into()
                    } else {
                        product_name.clone()
                    },
                    primitive_mode: PrimitiveMode3D::Triangles,
                    positions: op_pos,
                    normals: op_nrm,
                    has_authored_normals: true,
                    colors: op_col,
                    surface_ids: op_sid,
                    indices: op_idx,
                    material_idx: Some(0),
                    ..Default::default()
                };
                m_op.ensure_normals();
                model.meshes.push(m_op);
            }
            if !tr_idx.is_empty() {
                let mut m_tr = SubMesh {
                    name: if product_name.is_empty() {
                        "STEP Transparent Surfaces".into()
                    } else {
                        format!("{} (Transparent)", product_name)
                    },
                    primitive_mode: PrimitiveMode3D::Triangles,
                    positions: tr_pos,
                    normals: tr_nrm,
                    has_authored_normals: true,
                    colors: tr_col,
                    surface_ids: tr_sid,
                    indices: tr_idx,
                    material_idx: Some(1),
                    ..Default::default()
                };
                m_tr.ensure_normals();
                model.meshes.push(m_tr);
            }
        }
    }

    if !edge_positions.is_empty() {
        model.meshes.push(SubMesh {
            name: "B-Rep Topological Edges".into(),
            primitive_mode: PrimitiveMode3D::Lines,
            positions: edge_positions,
            colors: edge_colors,
            indices: edge_indices,
            ..Default::default()
        });
    }

    if model.meshes.is_empty() {
        return Err("STEP file parsed but contained no renderable geometry".into());
    }

    model.extra_notes.push(("CAD KERNEL".into(), "UFO Solidcore B-Rep Engine".into()));
    model.extra_notes.push(("SCHEMA".into(), schema.into()));
    if !product_name.is_empty() {
        model.extra_notes.push(("PRODUCT".into(), product_name));
    }
    model.extra_notes.push((
        "TOPOLOGY".into(),
        format!(
            "{} SOLIDS · {} FACES · {} EDGES",
            solid_count.max(1),
            face_count,
            edge_count
        ),
    ));
    if !surface_stats.is_empty() {
        let mut parts: Vec<String> = surface_stats
            .iter()
            .map(|(k, v)| format!("{}: {}", k, v))
            .collect();
        parts.sort();
        model.extra_notes.push(("SURFACES".into(), parts.join(" · ")));
    }
    model.finalize_stats();
    Ok(model)
}

fn parse_step_entities(text: &str) -> HashMap<u32, StepEntity> {
    let mut map = HashMap::new();
    // Locate DATA; section if present
    let body = text
        .find("DATA;")
        .map(|i| &text[i + 5..])
        .unwrap_or(text);

    // Strip /* ... */ comments and collect semicolon-terminated statements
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
        if b == b'\r' || b == b'\n' {
            stmt.push(' ');
        } else {
            stmt.push(b as char);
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
        let prev_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_';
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
    // Handle compound ISO-10303-21 complex entities like:
    // `( BOUNDED_SURFACE() B_SPLINE_SURFACE(3,3,((#1,#2,...)),...) B_SPLINE_SURFACE_WITH_KNOTS(...) RATIONAL_B_SPLINE_SURFACE(((1.,0.707,...))) ... )`
    if rhs.starts_with('(') && rhs.ends_with(')') {
        let inner = &rhs[1..rhs.len() - 1];
        // Compound B-Spline / Rational NURBS Surface: merge base + knots + weights!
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
        // Compound B-Spline / Rational NURBS Curve: merge base + knots + weights!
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
    inner
        .split(',')
        .filter_map(|part| parse_ref(part))
        .collect()
}

fn parse_f32(s: &str) -> Option<f32> {
    s.trim().replace('D', "E").replace('d', "e").parse::<f32>().ok()
}

fn parse_f32_tuple3(s: &str) -> Option<[f32; 3]> {
    let t = s.trim();
    let inner = t.strip_prefix('(')?.strip_suffix(')')?;
    let mut it = inner.split(',');
    let x = parse_f32(it.next()?)?;
    let y = parse_f32(it.next()?)?;
    let z = it.next().and_then(parse_f32).unwrap_or(0.0);
    Some([x, y, z])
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

fn extract_step_colors(entities: &HashMap<u32, StepEntity>) -> HashMap<u32, [u8; 4]> {
    let mut col_map = HashMap::new();
    let mut rgb_table: HashMap<u32, [u8; 4]> = HashMap::new();
    for (&id, ent) in entities {
        if ent.name == "COLOUR_RGB" && ent.args.len() >= 4 {
            if let (Some(r), Some(g), Some(b)) = (
                parse_f32(&ent.args[1]),
                parse_f32(&ent.args[2]),
                parse_f32(&ent.args[3]),
            ) {
                rgb_table.insert(
                    id,
                    [
                        (r.clamp(0.0, 1.0) * 255.0) as u8,
                        (g.clamp(0.0, 1.0) * 255.0) as u8,
                        (b.clamp(0.0, 1.0) * 255.0) as u8,
                        255,
                    ],
                );
            }
        }
    }
    // Walk STYLED_ITEM(name, styles, item_ref) -> recursively find any COLOUR_RGB
    for ent in entities.values() {
        if ent.name == "STYLED_ITEM" && ent.args.len() >= 3 {
            if let Some(target_id) = parse_ref(&ent.args[2]) {
                let mut stack = parse_ref_list(&ent.args[1]);
                let mut visited = 0;
                while let Some(sid) = stack.pop() {
                    visited += 1;
                    if visited > 16 {
                        break;
                    }
                    if let Some(&rgba) = rgb_table.get(&sid) {
                        col_map.insert(target_id, rgba);
                        break;
                    }
                    if let Some(se) = entities.get(&sid) {
                        for arg in &se.args {
                            if let Some(r) = parse_ref(arg) {
                                stack.push(r);
                            } else if arg.starts_with('(') {
                                stack.extend(parse_ref_list(arg));
                            }
                        }
                    }
                }
            }
        }
    }
    col_map
}

fn discretize_step_loop(
    entities: &HashMap<u32, StepEntity>,
    loop_id: u32,
    bound_orient: bool,
    edge_positions: &mut Vec<[f32; 3]>,
    edge_colors: &mut Vec<[u8; 4]>,
    edge_indices: &mut Vec<u32>,
    edge_count: &mut usize,
) -> Vec<[f32; 3]> {
    let lent = match entities.get(&loop_id) {
        Some(e) => e,
        None => return Vec::new(),
    };
    if lent.name == "POLY_LOOP" {
        let pids = parse_ref_list(lent.args.get(1).map(|s| s.as_str()).unwrap_or(""));
        let mut pts: Vec<[f32; 3]> = pids
            .into_iter()
            .filter_map(|id| step_point(entities, id))
            .collect();
        if !bound_orient {
            pts.reverse();
        }
        if pts.len() >= 2 {
            let mut closed = pts.clone();
            closed.push(pts[0]);
            push_polyline_edges(&closed, [28, 32, 38, 255], edge_positions, edge_colors, edge_indices);
        }
        return pts;
    }
    if lent.name != "EDGE_LOOP" || lent.args.len() < 2 {
        return Vec::new();
    }

    let oe_ids = parse_ref_list(&lent.args[1]);
    let mut loop_pts: Vec<[f32; 3]> = Vec::new();
    for oe_id in oe_ids {
        let oe = match entities.get(&oe_id) {
            Some(e) if e.name == "ORIENTED_EDGE" && e.args.len() >= 5 => e,
            _ => continue,
        };
        let ec_id = match parse_ref(&oe.args[3]) {
            Some(id) => id,
            None => continue,
        };
        let oe_orient = oe.args[4].trim() != ".F.";
        let pts = discretize_step_edge_curve(entities, ec_id, oe_orient);
        if pts.len() >= 2 {
            *edge_count += 1;
            push_polyline_edges(&pts, [28, 32, 38, 255], edge_positions, edge_colors, edge_indices);
            for (idx, pt) in pts.into_iter().enumerate() {
                if idx == 0 && !loop_pts.is_empty() {
                    if len3(sub3(*loop_pts.last().unwrap(), pt)) < 1e-4 {
                        continue;
                    }
                }
                loop_pts.push(pt);
            }
        }
    }
    if loop_pts.len() >= 2 && len3(sub3(*loop_pts.first().unwrap(), *loop_pts.last().unwrap())) < 1e-4 {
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
    let ec = match entities.get(&ec_id) {
        Some(e) if e.name == "EDGE_CURVE" && e.args.len() >= 5 => e,
        _ => return Vec::new(),
    };
    let p_start = parse_ref(&ec.args[1]).and_then(|id| step_point(entities, id));
    let p_end = parse_ref(&ec.args[2]).and_then(|id| step_point(entities, id));
    let geom_id = parse_ref(&ec.args[3]);
    let same_sense = ec.args[4].trim() != ".F.";

    let mut pts = Vec::new();
    if let (Some(ps), Some(pe)) = (p_start, p_end) {
        let closed_circle = len3(sub3(ps, pe)) < 1e-4;
        if let Some(mut gid) = geom_id {
            // Unwrap SURFACE_CURVE / SEAM_CURVE / INTERSECTION_CURVE (arg[1] is the 3D curve)
            for _ in 0..3 {
                if let Some(gent) = entities.get(&gid) {
                    if matches!(gent.name.as_str(), "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE") {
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
                    "B_SPLINE_CURVE_WITH_KNOTS" | "B_SPLINE_CURVE" | "BEZIER_CURVE" | "QUASI_UNIFORM_CURVE" | "UNIFORM_CURVE" => {
                        let cp_pair = gent
                            .args
                            .iter()
                            .enumerate()
                            .find(|(_, a)| a.trim_start().starts_with('(') && a.contains('#'));
                        if let Some((cp_idx, cpa)) = cp_pair {
                            let cps: Vec<[f32; 3]> = parse_ref_list(cpa)
                                .into_iter()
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
                                if let Some(w_arg) = gent.args.iter().find(|a| a.starts_with("WEIGHTS:")) {
                                    let parsed_w = parse_f32_list(w_arg.trim_start_matches("WEIGHTS:"));
                                    if parsed_w.len() == n {
                                        weights = parsed_w;
                                    }
                                }
                                let list_args: Vec<&String> = gent.args[cp_idx + 1..]
                                    .iter()
                                    .filter(|a| a.trim_start().starts_with('(') && !a.starts_with("WEIGHTS:"))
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
                                // Align curve direction to (ps -> pe) before edge orientation reversal
                                if pts.len() >= 2 {
                                    let d_fwd = len3(sub3(pts[0], ps)) + len3(sub3(*pts.last().unwrap(), pe));
                                    let d_rev = len3(sub3(pts[0], pe)) + len3(sub3(*pts.last().unwrap(), ps));
                                    if (!same_sense && (d_rev - d_fwd).abs() < 1e-3) || d_rev + 1e-4 < d_fwd {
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
    normal: [f32; 3],
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
) {
    let project = |p: [f32; 3]| -> [f32; 2] {
        let d = sub3(p, origin);
        [dot3(d, ax_x), dot3(d, ax_y)]
    };

    let mut poly2d: Vec<[f32; 2]> = outer.iter().map(|&p| project(p)).collect();
    let mut poly3d: Vec<[f32; 3]> = outer.to_vec();

    // Ensure outer polygon is CCW in 2D
    if signed_area_2d(&poly2d) < 0.0 {
        poly2d.reverse();
        poly3d.reverse();
    }

    // Bridge inner hole loops cleanly into the outer polygon (standard Solidcore/Earcut bridge)
    for hole in holes {
        if hole.len() < 3 {
            continue;
        }
        let mut h2: Vec<[f32; 2]> = hole.iter().map(|&p| project(p)).collect();
        let mut h3: Vec<[f32; 3]> = hole.clone();
        // Holes must be CW
        if signed_area_2d(&h2) > 0.0 {
            h2.reverse();
            h3.reverse();
        }
        // Find rightmost hole vertex and closest outer vertex to bridge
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
        // Splice hole into outer polygon at oi <-> hi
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
    let base = out_pos.len() as u32;
    for &pt in &poly3d {
        out_pos.push(pt);
        out_norm.push(normal);
        out_col.push(color);
    }
    for [a, b, c] in tris {
        out_idx.push(base + a as u32);
        out_idx.push(base + b as u32);
        out_idx.push(base + c as u32);
    }
}

fn tessellate_cylinder_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    radius: f32,
    same_sense: bool,
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
) {
    let mut z_min = f32::INFINITY;
    let mut z_max = f32::NEG_INFINITY;
    let mut angles: Vec<f32> = Vec::with_capacity(loop_pts.len());
    for &pt in loop_pts {
        let d = sub3(pt, origin);
        let z = dot3(d, ax_z);
        z_min = z_min.min(z);
        z_max = z_max.max(z);
        let a = dot3(d, ax_y).atan2(dot3(d, ax_x));
        angles.push(a);
    }
    if (z_max - z_min).abs() < 1e-5 {
        return;
    }
    let (a_start, a_sweep) = compute_angular_span(&angles);
    let segs_u = ((a_sweep.abs() / 0.22).ceil() as usize).clamp(6, 36);
    let segs_v = 2usize;
    let base = out_pos.len() as u32;
    for iv in 0..=segs_v {
        let z = z_min + (z_max - z_min) * (iv as f32 / segs_v as f32);
        for iu in 0..=segs_u {
            let a = a_start + a_sweep * (iu as f32 / segs_u as f32);
            let (s, c) = a.sin_cos();
            let rad_dir = add3(scale3(ax_x, c), scale3(ax_y, s));
            let pos = add3(add3(origin, scale3(ax_z, z)), scale3(rad_dir, radius));
            let norm = if same_sense { rad_dir } else { neg3(rad_dir) };
            out_pos.push(pos);
            out_norm.push(normalize3(norm));
            out_col.push(color);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, out_idx);
}

fn tessellate_cone_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    radius: f32,
    semi_angle: f32,
    same_sense: bool,
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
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
    let (sa, ca) = semi_angle.sin_cos();
    let base = out_pos.len() as u32;
    for iv in 0..=segs_v {
        let z = z_min + (z_max - z_min) * (iv as f32 / segs_v as f32);
        let r = (radius + z * tan_a).max(0.0);
        for iu in 0..=segs_u {
            let a = a_start + a_sweep * (iu as f32 / segs_u as f32);
            let (s, c) = a.sin_cos();
            let rad_dir = add3(scale3(ax_x, c), scale3(ax_y, s));
            let pos = add3(add3(origin, scale3(ax_z, z)), scale3(rad_dir, r));
            let raw_n = normalize3(sub3(scale3(rad_dir, ca), scale3(ax_z, sa)));
            out_pos.push(pos);
            out_norm.push(if same_sense { raw_n } else { neg3(raw_n) });
            out_col.push(color);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, out_idx);
}

fn tessellate_sphere_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    radius: f32,
    same_sense: bool,
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
) {
    let (mut lat_min, mut lat_max) = (-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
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
    let base = out_pos.len() as u32;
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
            out_pos.push(add3(origin, scale3(dir, radius)));
            out_norm.push(if same_sense { dir } else { neg3(dir) });
            out_col.push(color);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, out_idx);
}

fn tessellate_torus_face(
    loop_pts: &[[f32; 3]],
    origin: [f32; 3],
    ax_x: [f32; 3],
    ax_y: [f32; 3],
    ax_z: [f32; 3],
    major_r: f32,
    minor_r: f32,
    same_sense: bool,
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
) {
    let mut u_angles = Vec::new();
    let mut v_angles = Vec::new();
    for &pt in loop_pts {
        let d = sub3(pt, origin);
        let x = dot3(d, ax_x);
        let y = dot3(d, ax_y);
        let z = dot3(d, ax_z);
        u_angles.push(y.atan2(x));
        let radial = x.hypot(y) - major_r;
        v_angles.push(z.atan2(radial));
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
    let base = out_pos.len() as u32;
    for iv in 0..=segs_v {
        let v = v0 + vs * (iv as f32 / segs_v as f32);
        let (sv, cv) = v.sin_cos();
        for iu in 0..=segs_u {
            let u = u0 + us * (iu as f32 / segs_u as f32);
            let (su, cu) = u.sin_cos();
            let rad_dir = add3(scale3(ax_x, cu), scale3(ax_y, su));
            let n_dir = add3(scale3(rad_dir, cv), scale3(ax_z, sv));
            let pos = add3(
                add3(origin, scale3(rad_dir, major_r + minor_r * cv)),
                scale3(ax_z, minor_r * sv),
            );
            out_pos.push(pos);
            out_norm.push(if same_sense { n_dir } else { neg3(n_dir) });
            out_col.push(color);
        }
    }
    emit_grid_indices(base, segs_u, segs_v, same_sense, out_idx);
}

fn parse_f32_list(s: &str) -> Vec<f32> {
    let t = s.trim().trim_start_matches('(').trim_end_matches(')');
    t.split(',')
        .filter_map(|tok| tok.trim().parse::<f32>().ok())
        .collect()
}

fn parse_usize_list(s: &str) -> Vec<usize> {
    let t = s.trim().trim_start_matches('(').trim_end_matches(')');
    t.split(',')
        .filter_map(|tok| tok.trim().parse::<usize>().ok())
        .collect()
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
        }
        if out.len() == n_ctrl + deg + 1 && out.last() > out.first() {
            return out;
        }
    }
    build_clamped_uniform_knots(n_ctrl, deg)
}

/// Standard Cox-de Boor B-spline basis functions N_{i,p}(u) evaluated safely for both
/// clamped and unclamped/periodic knot vectors.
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

    fn eval_normal(&self, u: f32, v: f32, same_sense: bool) -> [f32; 3] {
        let (_, du, dv) = self.eval_with_derivs(u, v);
        let mut n = normalize3(cross3(du, dv));
        if len3(n) < 1e-5 {
            n = [0.0, 0.0, 1.0];
        }
        if !same_sense {
            n = neg3(n);
        }
        n
    }

    /// Closest-point projection of a 3D point Q onto the NURBS surface via coarse seed + damped Gauss-Newton.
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
            // Line search with backtracking
            let mut alpha = 1.0f32;
            let mut improved = false;
            for _ in 0..4 {
                let nu = (u + alpha * step_u).clamp(self.u0, self.u1);
                let nv = (v + alpha * step_v).clamp(self.v0, self.v1);
                let np = self.eval(nu, nv);
                let nd = sub3(np, q);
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

/// 2D Bowyer-Watson Delaunay triangulation in normalized [0, 1] x [0, 1] UV space.
fn delaunay_triangulate_2d(points: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    // Append 3 super-triangle vertices well outside [0, 1]^2
    let mut pts = Vec::with_capacity(n + 3);
    pts.extend_from_slice(points);
    let s0 = n;
    let s1 = n + 1;
    let s2 = n + 2;
    pts.push([-10.0, -10.0]);
    pts.push([20.0, -10.0]);
    pts.push([5.0, 20.0]);

    let in_circumcircle = |tri: [usize; 3], p: [f64; 2]| -> bool {
        let a = pts[tri[0]];
        let b = pts[tri[1]];
        let c = pts[tri[2]];
        let ax = a[0] - p[0];
        let ay = a[1] - p[1];
        let bx = b[0] - p[0];
        let by = b[1] - p[1];
        let cx = c[0] - p[0];
        let cy = c[1] - p[1];
        let a2 = ax * ax + ay * ay;
        let b2 = bx * bx + by * by;
        let c2 = cx * cx + cy * cy;
        let orient = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let det = ax * (by * c2 - b2 * cy) - ay * (bx * c2 - b2 * cx) + a2 * (bx * cy - by * cx);
        if orient >= 0.0 {
            det > 1e-12
        } else {
            det < -1e-12
        }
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
        // Collect boundary edges of the polygonal hole (edges shared by only 1 bad triangle)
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
                if i != j && ((edges[j].0 == u && edges[j].1 == v) || (edges[j].0 == v && edges[j].1 == u)) {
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

#[allow(clippy::too_many_arguments)]
fn tessellate_bspline_surface(
    entities: &HashMap<u32, StepEntity>,
    sent: &StepEntity,
    outer_loop: &[[f32; 3]],
    inner_loops: &[Vec<[f32; 3]>],
    same_sense: bool,
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
) -> bool {
    // 1. Find nested control point grid `((#1,#2),(#3,#4),...)` (tolerant of whitespace `( (`)
    let (grid_idx, grid_arg) = match sent
        .args
        .iter()
        .enumerate()
        .find(|(_, a)| is_nested_paren_list(a) && a.contains('#'))
    {
        Some(pair) => pair,
        None => return false,
    };
    let gtrim = grid_arg.trim();
    if !gtrim.starts_with('(') || !gtrim.ends_with(')') {
        return false;
    }
    let inner = &gtrim[1..gtrim.len() - 1];
    let rows_raw = split_step_args(inner);
    let mut grid: Vec<Vec<[f32; 3]>> = Vec::new();
    for r in rows_raw {
        let row: Vec<[f32; 3]> = parse_ref_list(&r)
            .into_iter()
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

    // 2. Extract U & V degrees (appear immediately before the control point grid in STEP)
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

    // 3. Extract optional rational NURBS 2D weight matrix (`WEIGHTS:((1.,0.707,...),...)`)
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

    // 4. Extract knot multiplicities & knot values after the control grid (if present)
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

    let u0 = u_knots[u_deg];
    let u1 = u_knots[nu];
    let v0 = v_knots[v_deg];
    let v1 = v_knots[nv];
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

    // 5. If this ADVANCED_FACE has a valid outer trim loop, bake a Trimmed NURBS Mesh in (u, v) space!
    if outer_loop.len() >= 3 {
        // Coarse 18x18 surface lookup table for fast closest-point UV seeding
        let cg = 18usize;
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

        let mut outer_uv_raw: Vec<([f32; 2], [f32; 3])> = Vec::with_capacity(outer_loop.len());
        let mut err_sum = 0.0f32;
        for &q in outer_loop {
            let (uv, err) = surf.project_point_to_uv(q, &coarse);
            err_sum += err;
            outer_uv_raw.push((uv, q));
        }
        let avg_err = err_sum / outer_loop.len() as f32;

        // Compute UV bounding box of the projected outer loop
        let mut u_lo = f32::INFINITY;
        let mut u_hi = f32::NEG_INFINITY;
        let mut v_lo = f32::INFINITY;
        let mut v_hi = f32::NEG_INFINITY;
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

            // Deduplicate normalized outer boundary loop
            let mut outer_norm: Vec<[f64; 2]> = Vec::with_capacity(outer_uv_raw.len());
            let mut outer_3d: Vec<[f32; 3]> = Vec::with_capacity(outer_uv_raw.len());
            for &(uv, q3) in &outer_uv_raw {
                let np = to_norm(uv);
                if outer_norm.last().map_or(true, |prev| {
                    let dx = np[0] - prev[0];
                    let dy = np[1] - prev[1];
                    dx * dx + dy * dy > 1e-8
                }) {
                    outer_norm.push(np);
                    outer_3d.push(q3);
                }
            }
            if outer_norm.len() > 2 {
                let first = outer_norm[0];
                let last = *outer_norm.last().unwrap();
                if (first[0] - last[0]).powi(2) + (first[1] - last[1]).powi(2) < 1e-8 {
                    outer_norm.pop();
                    outer_3d.pop();
                }
            }

            if outer_norm.len() >= 3 && poly_area_2d_f64(&outer_norm) > 1e-5 {
                // Project any inner hole loops into the same normalized UV space
                let mut hole_polys_norm: Vec<Vec<[f64; 2]>> = Vec::new();
                let mut hole_polys_3d: Vec<Vec<[f32; 3]>> = Vec::new();
                for hloop in inner_loops {
                    if hloop.len() < 3 {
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

                // Assemble triangulation point set: boundary loops + interior NURBS grid samples
                let mut tri_pts_norm: Vec<[f64; 2]> = Vec::new();
                let mut tri_snap_3d: Vec<Option<[f32; 3]>> = Vec::new();
                for (np, q3) in outer_norm.iter().zip(outer_3d.iter()) {
                    tri_pts_norm.push(*np);
                    tri_snap_3d.push(Some(*q3));
                }
                for (hp, h3) in hole_polys_norm.iter().zip(hole_polys_3d.iter()) {
                    for (np, q3) in hp.iter().zip(h3.iter()) {
                        tri_pts_norm.push(*np);
                        tri_snap_3d.push(Some(*q3));
                    }
                }

                let su = (nu * 3).clamp(10, 24);
                let sv = (nv * 3).clamp(10, 24);
                let margin = (0.35 / su.max(sv) as f64).powi(2);
                for i in 1..su {
                    let fu = i as f64 / su as f64;
                    for j in 1..sv {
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
                    let pa = tri_pts_norm[t[0]];
                    let pb = tri_pts_norm[t[1]];
                    let pc = tri_pts_norm[t[2]];
                    let cent = [(pa[0] + pb[0] + pc[0]) / 3.0, (pa[1] + pb[1] + pc[1]) / 3.0];
                    if !point_in_poly_2d_f64(cent, &outer_norm) {
                        continue;
                    }
                    if hole_polys_norm.iter().any(|hp| point_in_poly_2d_f64(cent, hp)) {
                        continue;
                    }
                    // Reject triangles whose edges bridge across concave cutouts or holes
                    let edge_mids = [
                        [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5],
                        [(pb[0] + pc[0]) * 0.5, (pb[1] + pc[1]) * 0.5],
                        [(pc[0] + pa[0]) * 0.5, (pc[1] + pa[1]) * 0.5],
                    ];
                    let mut bridges_outside = false;
                    for mid in edge_mids {
                        let on_outer = dist_sq_point_to_poly_edges_2d(mid, &outer_norm) < 1e-6;
                        if !on_outer && !point_in_poly_2d_f64(mid, &outer_norm) {
                            bridges_outside = true;
                            break;
                        }
                        if hole_polys_norm.iter().any(|hp| {
                            let on_hole = dist_sq_point_to_poly_edges_2d(mid, hp) < 1e-6;
                            !on_hole && point_in_poly_2d_f64(mid, hp)
                        }) {
                            bridges_outside = true;
                            break;
                        }
                    }
                    if bridges_outside {
                        continue;
                    }
                    // Ensure CCW in UV space, then apply same_sense
                    let area2 = (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]);
                    if area2.abs() < 1e-12 {
                        continue;
                    }
                    let ccw = if area2 > 0.0 {
                        [t[0], t[1], t[2]]
                    } else {
                        [t[0], t[2], t[1]]
                    };
                    if same_sense {
                        kept_tris.push(ccw);
                    } else {
                        kept_tris.push([ccw[0], ccw[2], ccw[1]]);
                    }
                }

                if !kept_tris.is_empty() {
                    let base = out_pos.len() as u32;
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
                        let n = surf.eval_normal(uv[0], uv[1], same_sense);
                        out_pos.push(p_final);
                        out_norm.push(n);
                        out_col.push(color);
                    }
                    for t in kept_tris {
                        out_idx.push(base + t[0] as u32);
                        out_idx.push(base + t[1] as u32);
                        out_idx.push(base + t[2] as u32);
                    }
                    return true;
                }
            }
        }
    }

    // 6. Untrimmed / periodic fallback: emit smooth full NURBS surface grid
    let su = (nu * 3).clamp(8, 28);
    let sv = (nv * 3).clamp(8, 28);
    let base = out_pos.len() as u32;
    for i in 0..=su {
        let u = u0 + (u1 - u0) * (i as f32 / su as f32);
        for j in 0..=sv {
            let v = v0 + (v1 - v0) * (j as f32 / sv as f32);
            out_pos.push(surf.eval(u, v));
            out_norm.push(surf.eval_normal(u, v, same_sense));
            out_col.push(color);
        }
    }
    emit_grid_indices(base, sv, su, same_sense, out_idx);
    true
}

#[allow(clippy::too_many_arguments)]
fn tessellate_step_extrusion_surface(
    entities: &HashMap<u32, StepEntity>,
    sent: &StepEntity,
    outer_loop: &[[f32; 3]],
    same_sense: bool,
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
) -> bool {
    if outer_loop.len() < 3 || sent.args.len() < 3 {
        return false;
    }
    let dir_id = match parse_ref(&sent.args[2]) {
        Some(id) => id,
        None => return false,
    };
    let dir_vec = match entities.get(&dir_id) {
        Some(v) if v.name == "VECTOR" && v.args.len() >= 2 => {
            parse_ref(&v.args[1]).and_then(|d| step_dir(entities, d))
        }
        _ => step_dir(entities, dir_id),
    };
    let Some(ext_dir) = dir_vec else { return false };
    let ext_dir = normalize3(ext_dir);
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
    // Extract unique profile points near t_min
    let mut profile: Vec<[f32; 3]> = outer_loop
        .iter()
        .copied()
        .filter(|&p| (dot3(p, ext_dir) - t_min).abs() < (t_max - t_min) * 0.25)
        .collect();
    if profile.len() < 2 {
        return false;
    }
    profile.dedup_by(|a, b| len3(sub3(*a, *b)) < 1e-4);
    if profile.len() < 2 {
        return false;
    }
    let span = t_max - t_min;
    let base = out_pos.len() as u32;
    let np = profile.len();
    for v_step in 0..=1 {
        let shift = scale3(ext_dir, v_step as f32 * span);
        for i in 0..np {
            let p = add3(profile[i], shift);
            let tang = sub3(profile[(i + 1).min(np - 1)], profile[i.saturating_sub(1)]);
            let mut n = normalize3(cross3(tang, ext_dir));
            if !same_sense {
                n = neg3(n);
            }
            out_pos.push(p);
            out_norm.push(n);
            out_col.push(color);
        }
    }
    emit_grid_indices(base, np - 1, 1, same_sense, out_idx);
    true
}

#[allow(clippy::too_many_arguments)]
fn tessellate_step_revolution_surface(
    entities: &HashMap<u32, StepEntity>,
    sent: &StepEntity,
    outer_loop: &[[f32; 3]],
    same_sense: bool,
    color: [u8; 4],
    out_pos: &mut Vec<[f32; 3]>,
    out_norm: &mut Vec<[f32; 3]>,
    out_col: &mut Vec<[u8; 4]>,
    out_idx: &mut Vec<u32>,
) -> bool {
    if outer_loop.len() < 3 || sent.args.len() < 3 {
        return false;
    }
    let ax_id = match parse_ref(&sent.args[2]) {
        Some(id) => id,
        None => return false,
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
        let r = (x * x + y * y).sqrt();
        angles.push(y.atan2(x));
        rz_pts.push((r, z));
    }
    rz_pts.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut profile: Vec<(f32, f32)> = Vec::new();
    for pt in rz_pts {
        if profile.last().map(|l| (l.1 - pt.1).abs() > 1e-4 || (l.0 - pt.0).abs() > 1e-4).unwrap_or(true) {
            profile.push(pt);
        }
    }
    if profile.len() < 2 {
        return false;
    }
    let (a0, a_span) = compute_angular_span(&angles);
    let segs_u = ((a_span / std::f32::consts::TAU) * 28.0).round().clamp(6.0, 28.0) as usize;
    let nv = profile.len().min(20);
    let step = (profile.len() - 1) as f32 / (nv - 1) as f32;
    let sampled_prof: Vec<(f32, f32)> = (0..nv)
        .map(|i| profile[((i as f32 * step).round() as usize).min(profile.len() - 1)])
        .collect();
    let base = out_pos.len() as u32;
    for iv in 0..nv {
        let (r, z) = sampled_prof[iv];
        let (r_prev, z_prev) = sampled_prof[iv.saturating_sub(1)];
        let (r_next, z_next) = sampled_prof[(iv + 1).min(nv - 1)];
        let dr = r_next - r_prev;
        let dz = z_next - z_prev;
        for iu in 0..=segs_u {
            let ang = a0 + a_span * (iu as f32 / segs_u as f32);
            let (sa, ca) = ang.sin_cos();
            let rad_dir = add3(scale3(ax_x, ca), scale3(ax_y, sa));
            let p = add3(add3(origin, scale3(rad_dir, r)), scale3(ax_z, z));
            let mut n = normalize3(add3(scale3(rad_dir, dz), scale3(ax_z, -dr)));
            if len3(n) < 1e-5 {
                n = rad_dir;
            }
            if !same_sense {
                n = neg3(n);
            }
            out_pos.push(p);
            out_norm.push(n);
            out_col.push(color);
        }
    }
    emit_grid_indices(base, segs_u, nv - 1, same_sense, out_idx);
    true
}

fn compute_angular_span(angles: &[f32]) -> (f32, f32) {
    if angles.is_empty() {
        return (0.0, std::f32::consts::TAU);
    }
    let mut sorted: Vec<f32> = angles
        .iter()
        .map(|&a| {
            let m = a.rem_euclid(std::f32::consts::TAU);
            m
        })
        .collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // Find largest angular gap; complement of largest gap is the true arc span!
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
            gap_end = if i + 1 < sorted.len() { sorted[i + 1] } else { sorted[0] };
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

// ============================================================================
// TIER 2B: IGES (.igs / .iges) 80-COLUMN CAD PARSER
// ============================================================================

fn decode_iges_brep(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut param_map: HashMap<u32, (u32, String)> = HashMap::new();
    let mut dir_types: HashMap<u32, u32> = HashMap::new();
    let mut dir_pstart: HashMap<u32, u32> = HashMap::new();
    let mut dir_order: Vec<(u32, u32)> = Vec::new();
    let mut prev_dir: Option<(u32, u32, u32)> = None;

    for line in text.lines() {
        if line.len() < 73 {
            continue;
        }
        let sec = line.as_bytes()[72] as char;
        match sec {
            'D' => {
                let seq = line[73..].trim().parse::<u32>().unwrap_or(0);
                if seq % 2 == 1 {
                    let etype = line[0..8].trim().parse::<u32>().unwrap_or(0);
                    let pdata = line[8..16].trim().parse::<u32>().unwrap_or(0);
                    prev_dir = Some((seq, etype, pdata));
                    dir_types.insert(seq, etype);
                    dir_pstart.insert(seq, pdata);
                } else if let Some((dseq, etype, pdata)) = prev_dir.take() {
                    dir_order.push((dseq, etype));
                    let _ = pdata;
                }
            }
            'P' => {
                let dptr = line[64..72].trim().parse::<u32>().unwrap_or(0);
                let payload = line[0..64].trim();
                let etype = *dir_types.get(&dptr).unwrap_or(&0);
                param_map
                    .entry(dptr)
                    .and_modify(|e| e.1.push_str(payload))
                    .or_insert((etype, payload.to_string()));
            }
            _ => {}
        }
    }

    let mut edge_positions = Vec::new();
    let mut edge_colors = Vec::new();
    let mut edge_indices = Vec::new();
    let mut entity_counts: HashMap<u32, usize> = HashMap::new();

    for (dseq, etype) in &dir_order {
        *entity_counts.entry(*etype).or_insert(0) += 1;
        let Some((_, raw)) = param_map.get(dseq) else {
            continue;
        };
        let cleaned = raw.trim_end_matches(';');
        let nums: Vec<f32> = cleaned
            .split(',')
            .filter_map(|s| parse_f32(s))
            .collect();
        match *etype {
            // 110: Line
            110 if nums.len() >= 7 => {
                let p0 = [nums[1], nums[2], nums[3]];
                let p1 = [nums[4], nums[5], nums[6]];
                push_polyline_edges(
                    &[p0, p1],
                    [200, 253, 1, 255],
                    &mut edge_positions,
                    &mut edge_colors,
                    &mut edge_indices,
                );
            }
            // 100: Circular Arc
            100 if nums.len() >= 8 => {
                let zt = nums[1];
                let (cx, cy) = (nums[2], nums[3]);
                let (sx, sy) = (nums[4], nums[5]);
                let (ex, ey) = (nums[6], nums[7]);
                let r = (sx - cx).hypot(sy - cy);
                let a0 = (sy - cy).atan2(sx - cx);
                let a1 = (ey - cy).atan2(ex - cx);
                let mut sweep = a1 - a0;
                if sweep <= 1e-4 {
                    sweep += std::f32::consts::TAU;
                }
                let segs = ((sweep / 0.22).ceil() as usize).clamp(6, 32);
                let mut pts = Vec::with_capacity(segs + 1);
                for k in 0..=segs {
                    let a = a0 + sweep * (k as f32 / segs as f32);
                    pts.push([cx + r * a.cos(), cy + r * a.sin(), zt]);
                }
                push_polyline_edges(
                    &pts,
                    [100, 210, 255, 255],
                    &mut edge_positions,
                    &mut edge_colors,
                    &mut edge_indices,
                );
            }
            // 106: Copious Data (3D polyline)
            106 if nums.len() >= 9 => {
                let ip = nums[1] as i32;
                let npts = nums[2] as usize;
                let mut pts = Vec::new();
                if ip == 2 || ip == 12 {
                    for k in 0..npts {
                        let base = 3 + k * 3;
                        if base + 2 < nums.len() {
                            pts.push([nums[base], nums[base + 1], nums[base + 2]]);
                        }
                    }
                } else if ip == 1 || ip == 11 {
                    let z = nums[3];
                    for k in 0..npts {
                        let base = 4 + k * 2;
                        if base + 1 < nums.len() {
                            pts.push([nums[base], nums[base + 1], z]);
                        }
                    }
                }
                push_polyline_edges(
                    &pts,
                    [200, 212, 226, 255],
                    &mut edge_positions,
                    &mut edge_colors,
                    &mut edge_indices,
                );
            }
            // 126: Rational B-Spline Curve
            126 if nums.len() >= 12 => {
                let k_idx = nums[1] as usize; // upper index of sum (k+1 control pts)
                let m_deg = nums[2] as usize;
                let n_knots = k_idx + m_deg + 2;
                let n_weights = k_idx + 1;
                let cp_start = 7 + n_knots + n_weights;
                let mut cps = Vec::new();
                for j in 0..=k_idx {
                    let idx = cp_start + j * 3;
                    if idx + 2 < nums.len() {
                        cps.push([nums[idx], nums[idx + 1], nums[idx + 2]]);
                    }
                }
                if cps.len() >= 2 {
                    let pts = eval_uniform_bspline_curve(&cps, 18);
                    push_polyline_edges(
                        &pts,
                        [180, 230, 255, 255],
                        &mut edge_positions,
                        &mut edge_colors,
                        &mut edge_indices,
                    );
                }
            }
            _ => {}
        }
    }

    if edge_positions.is_empty() {
        return Err("IGES file contained no decodable curve/surface entities".into());
    }

    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Iges;
    model.format_label = "IGES CAD Exchange".into();
    model.meshes.push(SubMesh {
        name: "IGES B-Rep Curves".into(),
        primitive_mode: PrimitiveMode3D::Lines,
        positions: edge_positions,
        colors: edge_colors,
        indices: edge_indices,
        ..Default::default()
    });
    model.extra_notes.push((
        "IGES ENTITIES".into(),
        format!("{} DIRECTORY ENTRIES", dir_order.len()),
    ));
    model.finalize_stats();
    Ok(model)
}

// ============================================================================
// TIER 2C: OPENCASCADE NATIVE BREP (.brep / .brp) & FREECAD (.fcstd)
// ============================================================================

fn decode_occt_brep(bytes: &[u8], label: &str) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();

    let mut tri_pos = Vec::new();
    let mut tri_idx = Vec::new();
    let mut tri_col = Vec::new();
    let mut edge_pos = Vec::new();
    let mut edge_col = Vec::new();
    let mut edge_idx = Vec::new();

    let mut i = 0usize;
    while i < lines.len() {
        let l = lines[i].trim();
        if l.starts_with("Triangulations ") {
            let count = l
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            i += 1;
            for _ in 0..count {
                while i < lines.len() && lines[i].trim().is_empty() {
                    i += 1;
                }
                if i >= lines.len() {
                    break;
                }
                let header: Vec<&str> = lines[i].split_whitespace().collect();
                if header.len() < 3 {
                    i += 1;
                    continue;
                }
                let nv = header[0].parse::<usize>().unwrap_or(0);
                let nt = header[1].parse::<usize>().unwrap_or(0);
                let has_uv = header[2] == "1";
                i += 1;
                // Collect all whitespace-separated tokens for this triangulation block
                let need_floats = nv * 3 + if has_uv { nv * 2 } else { 0 };
                let need_ints = nt * 3;
                let mut tokens: Vec<&str> = Vec::with_capacity(need_floats + need_ints);
                while i < lines.len() && tokens.len() < need_floats + need_ints {
                    tokens.extend(lines[i].split_whitespace());
                    i += 1;
                }
                if tokens.len() >= need_floats + need_ints {
                    let base = tri_pos.len() as u32;
                    for v in 0..nv {
                        let x = tokens[v * 3].parse::<f32>().unwrap_or(0.0);
                        let y = tokens[v * 3 + 1].parse::<f32>().unwrap_or(0.0);
                        let z = tokens[v * 3 + 2].parse::<f32>().unwrap_or(0.0);
                        tri_pos.push([x, y, z]);
                        tri_col.push([186, 198, 212, 255]);
                    }
                    for t in 0..nt {
                        let a = tokens[need_floats + t * 3].parse::<u32>().unwrap_or(1);
                        let b = tokens[need_floats + t * 3 + 1].parse::<u32>().unwrap_or(1);
                        let c = tokens[need_floats + t * 3 + 2].parse::<u32>().unwrap_or(1);
                        if a >= 1 && b >= 1 && c >= 1 {
                            tri_idx.push(base + a - 1);
                            tri_idx.push(base + b - 1);
                            tri_idx.push(base + c - 1);
                        }
                    }
                }
            }
            continue;
        } else if l.starts_with("Polygon3D ") {
            let count = l
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            i += 1;
            for _ in 0..count {
                while i < lines.len() && lines[i].trim().is_empty() {
                    i += 1;
                }
                if i >= lines.len() {
                    break;
                }
                let np = lines[i]
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0);
                i += 1; // skip deflection/has_params line
                if i < lines.len() {
                    i += 1;
                }
                let mut floats: Vec<f32> = Vec::with_capacity(np * 3);
                while i < lines.len() && floats.len() < np * 3 {
                    for tok in lines[i].split_whitespace() {
                        if let Ok(v) = tok.parse::<f32>() {
                            floats.push(v);
                        }
                    }
                    i += 1;
                }
                let pts: Vec<[f32; 3]> = floats
                    .chunks_exact(3)
                    .map(|c| [c[0], c[1], c[2]])
                    .collect();
                push_polyline_edges(&pts, [28, 32, 38, 255], &mut edge_pos, &mut edge_col, &mut edge_idx);
            }
            continue;
        }
        i += 1;
    }

    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Brep;
    model.format_label = label.into();
    model.materials.push(Material3D {
        name: "OCCT B-Rep Solid".into(),
        base_color: [0.74, 0.78, 0.83, 1.0],
        metallic: 0.25,
        roughness: 0.42,
        ..Default::default()
    });
    if !tri_pos.is_empty() {
        let mut sm = SubMesh {
            name: "OCCT Triangulation".into(),
            primitive_mode: PrimitiveMode3D::Triangles,
            positions: tri_pos,
            colors: tri_col,
            indices: tri_idx,
            material_idx: Some(0),
            ..Default::default()
        };
        sm.ensure_normals();
        model.meshes.push(sm);
    }
    if !edge_pos.is_empty() {
        model.meshes.push(SubMesh {
            name: "OCCT Polygon3D Edges".into(),
            primitive_mode: PrimitiveMode3D::Lines,
            positions: edge_pos,
            colors: edge_col,
            indices: edge_idx,
            ..Default::default()
        });
    }
    if model.meshes.is_empty() {
        return Err("OCCT BREP file had no embedded Triangulations or Polygon3D curves (install FreeCAD/Gmsh for full analytical meshing)".into());
    }
    add_crease_edges_if_missing(&mut model, 28.0);
    model.extra_notes.push(("CAD KERNEL".into(), "Native OCCT BREP Mesh".into()));
    model.finalize_stats();
    Ok(model)
}

fn decode_freecad_fcstd(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Invalid FreeCAD .FCStd archive: {}", e))?;
    let mut merged = LoadedModel3D::default();
    merged.kind = Model3DKind::FreeCad;
    merged.format_label = "FreeCAD Project (.FCStd)".into();
    merged.materials.push(Material3D {
        name: "FreeCAD Part".into(),
        base_color: [0.74, 0.78, 0.83, 1.0],
        metallic: 0.25,
        roughness: 0.42,
        ..Default::default()
    });
    let mut brp_count = 0usize;
    for idx in 0..zip.len() {
        if let Ok(mut entry) = zip.by_index(idx) {
            let name = entry.name().to_string();
            if name.to_ascii_lowercase().ends_with(".brp")
                || name.to_ascii_lowercase().ends_with(".brep")
            {
                let mut buf = Vec::new();
                if entry.read_to_end(&mut buf).is_ok() {
                    if let Ok(sub) = decode_occt_brep(&buf, &name) {
                        brp_count += 1;
                        for mut m in sub.meshes {
                            m.name = name.clone();
                            if m.primitive_mode == PrimitiveMode3D::Triangles {
                                m.material_idx = Some(0);
                            }
                            merged.meshes.push(m);
                        }
                    }
                }
            }
        }
    }
    if merged.meshes.is_empty() {
        return Err("FreeCAD .FCStd contained no pre-meshed .brp shapes".into());
    }
    merged
        .extra_notes
        .push(("FREECAD SHAPES".into(), format!("{} OCCT .BRP BODIES", brp_count)));
    merged.finalize_stats();
    Ok(merged)
}

// ============================================================================
// TIER 2D: DXF (.dxf) 2D/3D CAD DRAFTING PARSER
// ============================================================================

fn decode_dxf(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    let mut pairs: Vec<(i32, &str)> = Vec::with_capacity(lines.len() / 2);
    let mut i = 0;
    while i + 1 < lines.len() {
        if let Ok(code) = lines[i].trim().parse::<i32>() {
            pairs.push((code, lines[i + 1].trim()));
        }
        i += 2;
    }

    let mut edge_pos = Vec::new();
    let mut edge_col = Vec::new();
    let mut edge_idx = Vec::new();
    let mut tri_pos = Vec::new();
    let mut tri_col = Vec::new();
    let mut tri_idx = Vec::new();

    // CADCraft `choose_origin` precision pattern: latch first finite world coordinate in f64
    // and rebase all vertices in f64 before casting to f32 so large GIS/survey DXFs never jitter.
    const MAX_DXF_ENTITIES: usize = 250_000;
    let mut world_origin: Option<[f64; 3]> = None;
    let mut rebase_pt = |x: f64, y: f64, z: f64| -> [f32; 3] {
        let fx = if x.is_finite() { x } else { 0.0 };
        let fy = if y.is_finite() { y } else { 0.0 };
        let fz = if z.is_finite() { z } else { 0.0 };
        let o = *world_origin.get_or_insert([fx, fy, fz]);
        [(fx - o[0]) as f32, (fy - o[1]) as f32, (fz - o[2]) as f32]
    };

    let mut in_entities = false;
    let mut entity_count = 0usize;
    let mut idx = 0usize;

    while idx < pairs.len() && entity_count < MAX_DXF_ENTITIES {
        let (code, val) = pairs[idx];
        if code == 2 && val == "ENTITIES" {
            in_entities = true;
            idx += 1;
            continue;
        }
        if code == 0 && val == "ENDSEC" {
            in_entities = false;
            idx += 1;
            continue;
        }
        if in_entities && code == 0 {
            let etype = val;
            idx += 1;
            let mut props: Vec<(i32, &str)> = Vec::new();
            while idx < pairs.len() && pairs[idx].0 != 0 {
                props.push(pairs[idx]);
                idx += 1;
            }
            let aci = props
                .iter()
                .find(|(c, _)| *c == 62)
                .and_then(|(_, v)| v.parse::<i32>().ok())
                .unwrap_or(7);
            let col = dxf_aci_color(aci);
            let get_f64 = |c_target: i32| -> f64 {
                props
                    .iter()
                    .find(|(c, _)| *c == c_target)
                    .and_then(|(_, v)| v.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0)
            };

            match etype {
                "LINE" => {
                    entity_count += 1;
                    let p0 = rebase_pt(get_f64(10), get_f64(20), get_f64(30));
                    let p1 = rebase_pt(get_f64(11), get_f64(21), get_f64(31));
                    push_polyline_edges(&[p0, p1], col, &mut edge_pos, &mut edge_col, &mut edge_idx);
                }
                "CIRCLE" => {
                    entity_count += 1;
                    let (cx, cy, cz) = (get_f64(10), get_f64(20), get_f64(30));
                    let r = get_f64(40);
                    let segs = 36;
                    let mut pts = Vec::with_capacity(segs + 1);
                    for k in 0..=segs {
                        let a = (k as f64 / segs as f64) * std::f64::consts::TAU;
                        pts.push(rebase_pt(cx + r * a.cos(), cy + r * a.sin(), cz));
                    }
                    push_polyline_edges(&pts, col, &mut edge_pos, &mut edge_col, &mut edge_idx);
                }
                "ARC" => {
                    entity_count += 1;
                    let (cx, cy, cz) = (get_f64(10), get_f64(20), get_f64(30));
                    let r = get_f64(40);
                    let a0 = get_f64(50).to_radians();
                    let a1 = get_f64(51).to_radians();
                    let mut sweep = a1 - a0;
                    if sweep <= 0.0 {
                        sweep += std::f64::consts::TAU;
                    }
                    let segs = ((sweep / 0.18).ceil() as usize).clamp(4, 36);
                    let mut pts = Vec::with_capacity(segs + 1);
                    for k in 0..=segs {
                        let a = a0 + sweep * (k as f64 / segs as f64);
                        pts.push(rebase_pt(cx + r * a.cos(), cy + r * a.sin(), cz));
                    }
                    push_polyline_edges(&pts, col, &mut edge_pos, &mut edge_col, &mut edge_idx);
                }
                "LWPOLYLINE" => {
                    entity_count += 1;
                    let closed = props
                        .iter()
                        .find(|(c, _)| *c == 70)
                        .and_then(|(_, v)| v.parse::<i32>().ok())
                        .unwrap_or(0)
                        & 1
                        != 0;
                    let elev = get_f64(38);
                    let mut pts = Vec::new();
                    let mut cur_x: Option<f64> = None;
                    for &(c, v) in &props {
                        if c == 10 {
                            cur_x = v.parse::<f64>().ok();
                        } else if c == 20 {
                            if let (Some(x), Ok(y)) = (cur_x.take(), v.parse::<f64>()) {
                                pts.push(rebase_pt(x, y, elev));
                            }
                        }
                    }
                    if closed && pts.len() >= 2 {
                        pts.push(pts[0]);
                    }
                    push_polyline_edges(&pts, col, &mut edge_pos, &mut edge_col, &mut edge_idx);
                }
                "SPLINE" => {
                    entity_count += 1;
                    let mut cps = Vec::new();
                    let mut x: Option<f64> = None;
                    let mut y: Option<f64> = None;
                    for &(c, v) in &props {
                        if c == 10 {
                            x = v.parse::<f64>().ok();
                        } else if c == 20 {
                            y = v.parse::<f64>().ok();
                        } else if c == 30 {
                            if let (Some(xv), Some(yv), Ok(zv)) = (x.take(), y.take(), v.parse::<f64>()) {
                                cps.push(rebase_pt(xv, yv, zv));
                            }
                        }
                    }
                    if cps.len() >= 2 {
                        let pts = eval_uniform_bspline_curve(&cps, 24);
                        push_polyline_edges(&pts, col, &mut edge_pos, &mut edge_col, &mut edge_idx);
                    }
                }
                "3DFACE" | "SOLID" => {
                    entity_count += 1;
                    let p0 = rebase_pt(get_f64(10), get_f64(20), get_f64(30));
                    let p1 = rebase_pt(get_f64(11), get_f64(21), get_f64(31));
                    let p2 = rebase_pt(get_f64(12), get_f64(22), get_f64(32));
                    let p3 = rebase_pt(get_f64(13), get_f64(23), get_f64(33));
                    let base = tri_pos.len() as u32;
                    tri_pos.extend_from_slice(&[p0, p1, p2, p3]);
                    tri_col.extend_from_slice(&[col, col, col, col]);
                    tri_idx.extend_from_slice(&[base, base + 1, base + 2]);
                    if len3(sub3(p2, p3)) > 1e-5 {
                        tri_idx.extend_from_slice(&[base, base + 2, base + 3]);
                    }
                    push_polyline_edges(&[p0, p1, p2, p3, p0], col, &mut edge_pos, &mut edge_col, &mut edge_idx);
                }
                _ => {}
            }
            continue;
        }
        idx += 1;
    }

    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Dxf;
    model.format_label = "AutoCAD DXF Drafting".into();
    if !tri_pos.is_empty() {
        let mut sm = SubMesh {
            name: "DXF 3DFaces".into(),
            primitive_mode: PrimitiveMode3D::Triangles,
            positions: tri_pos,
            colors: tri_col,
            indices: tri_idx,
            ..Default::default()
        };
        sm.ensure_normals();
        model.meshes.push(sm);
    }
    if !edge_pos.is_empty() {
        model.meshes.push(SubMesh {
            name: "DXF Entities".into(),
            primitive_mode: PrimitiveMode3D::Lines,
            positions: edge_pos,
            colors: edge_col,
            indices: edge_idx,
            ..Default::default()
        });
    }
    if model.meshes.is_empty() {
        return Err("DXF file contained no supported ENTITIES".into());
    }
    model
        .extra_notes
        .push(("DXF ENTITIES".into(), format!("{} GEOMETRY ENTITIES", entity_count)));
    model.finalize_stats();
    Ok(model)
}

fn dxf_aci_color(aci: i32) -> [u8; 4] {
    match aci.abs() {
        1 => [255, 75, 75, 255],    // Red
        2 => [255, 225, 65, 255],   // Yellow
        3 => [100, 240, 120, 255],  // Green
        4 => [80, 225, 255, 255],   // Cyan
        5 => [100, 150, 255, 255],  // Blue
        6 => [235, 110, 255, 255],  // Magenta
        8 => [140, 146, 156, 255],  // Gray
        _ => [225, 232, 240, 255],  // White / Default
    }
}

// ============================================================================
// TIER 2E: IFC (.ifc) BIM ARCHITECTURE PARSER
// ============================================================================

fn decode_ifc_bim(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let entities = parse_step_entities(&text);
    let mut tri_pos = Vec::new();
    let mut tri_norm = Vec::new();
    let mut tri_col = Vec::new();
    let mut tri_idx = Vec::new();
    let mut edge_pos = Vec::new();
    let mut edge_col = Vec::new();
    let mut edge_idx = Vec::new();

    let mut solid_count = 0usize;
    for ent in entities.values() {
        // 1. IFCEXTRUDEDAREASOLID(SweptArea, Position, ExtrudedDirection, Depth)
        if ent.name == "IFCEXTRUDEDAREASOLID" && ent.args.len() >= 4 {
            let area_id = match parse_ref(&ent.args[0]) {
                Some(id) => id,
                None => continue,
            };
            let pos_id = parse_ref(&ent.args[1]);
            let dir_id = parse_ref(&ent.args[2]);
            let depth = parse_f32(&ent.args[3]).unwrap_or(1.0);
            let prof_pts = extract_ifc_profile_2d(&entities, area_id);
            if prof_pts.len() >= 3 && depth.abs() > 1e-5 {
                solid_count += 1;
                let (origin, ax_x, ax_y, ax_z) = pos_id
                    .and_then(|id| parse_ifc_axis2(&entities, id))
                    .unwrap_or(([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
                let ext_dir = dir_id
                    .and_then(|id| entities.get(&id))
                    .and_then(|e| parse_f32_tuple3(e.args.first()?))
                    .map(normalize3)
                    .unwrap_or([0.0, 0.0, 1.0]);
                let world_ext = add3(
                    add3(scale3(ax_x, ext_dir[0]), scale3(ax_y, ext_dir[1])),
                    scale3(ax_z, ext_dir[2]),
                );
                let bot: Vec<[f32; 3]> = prof_pts
                    .iter()
                    .map(|p| add3(origin, add3(scale3(ax_x, p[0]), scale3(ax_y, p[1]))))
                    .collect();
                let top: Vec<[f32; 3]> = bot
                    .iter()
                    .map(|&p| add3(p, scale3(world_ext, depth)))
                    .collect();
                let col = [192, 202, 214, 255];
                tessellate_planar_face_with_holes(
                    &bot,
                    &[],
                    origin,
                    ax_x,
                    ax_y,
                    neg3(ax_z),
                    col,
                    &mut tri_pos,
                    &mut tri_norm,
                    &mut tri_col,
                    &mut tri_idx,
                );
                tessellate_planar_face_with_holes(
                    &top,
                    &[],
                    add3(origin, scale3(world_ext, depth)),
                    ax_x,
                    ax_y,
                    ax_z,
                    col,
                    &mut tri_pos,
                    &mut tri_norm,
                    &mut tri_col,
                    &mut tri_idx,
                );
                // Side walls
                for k in 0..bot.len() {
                    let kn = (k + 1) % bot.len();
                    let b0 = bot[k];
                    let b1 = bot[kn];
                    let t1 = top[kn];
                    let t0 = top[k];
                    let n = normalize3(cross3(sub3(b1, b0), sub3(t0, b0)));
                    let base = tri_pos.len() as u32;
                    tri_pos.extend_from_slice(&[b0, b1, t1, t0]);
                    tri_norm.extend_from_slice(&[n, n, n, n]);
                    tri_col.extend_from_slice(&[col, col, col, col]);
                    tri_idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                    push_polyline_edges(&[b0, b1, t1, t0, b0], [28, 32, 38, 255], &mut edge_pos, &mut edge_col, &mut edge_idx);
                }
            }
        }
        // 2. IFCPOLYLOOP (from IFCFACETEDBREP)
        else if ent.name == "IFCPOLYLOOP" && !ent.args.is_empty() {
            let pts: Vec<[f32; 3]> = parse_ref_list(&ent.args[0])
                .into_iter()
                .filter_map(|id| {
                    let pe = entities.get(&id)?;
                    parse_f32_tuple3(pe.args.first()?)
                })
                .collect();
            if pts.len() >= 3 {
                solid_count += 1;
                let (origin, ax_x, ax_y, ax_z) = compute_best_fit_plane(&pts);
                tessellate_planar_face_with_holes(
                    &pts,
                    &[],
                    origin,
                    ax_x,
                    ax_y,
                    ax_z,
                    [184, 198, 212, 255],
                    &mut tri_pos,
                    &mut tri_norm,
                    &mut tri_col,
                    &mut tri_idx,
                );
                let mut closed = pts;
                closed.push(closed[0]);
                push_polyline_edges(&closed, [28, 32, 38, 255], &mut edge_pos, &mut edge_col, &mut edge_idx);
            }
        }
    }

    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Ifc;
    model.format_label = "IFC BIM Architecture".into();
    if !tri_pos.is_empty() {
        let mut sm = SubMesh {
            name: "IFC Building Elements".into(),
            primitive_mode: PrimitiveMode3D::Triangles,
            positions: tri_pos,
            normals: tri_norm,
            has_authored_normals: true,
            colors: tri_col,
            indices: tri_idx,
            ..Default::default()
        };
        sm.ensure_normals();
        model.meshes.push(sm);
    }
    if !edge_pos.is_empty() {
        model.meshes.push(SubMesh {
            name: "IFC Architectural Edges".into(),
            primitive_mode: PrimitiveMode3D::Lines,
            positions: edge_pos,
            colors: edge_col,
            indices: edge_idx,
            ..Default::default()
        });
    }
    if model.meshes.is_empty() {
        return Err("IFC file parsed but contained no extrusions or faceted B-Reps".into());
    }
    model
        .extra_notes
        .push(("BIM ELEMENTS".into(), format!("{} SOLIDS / FACES", solid_count)));
    model.finalize_stats();
    Ok(model)
}

fn parse_ifc_axis2(
    entities: &HashMap<u32, StepEntity>,
    id: u32,
) -> Option<([f32; 3], [f32; 3], [f32; 3], [f32; 3])> {
    let ent = entities.get(&id)?;
    let origin = parse_ref(ent.args.first()?)
        .and_then(|p| entities.get(&p))
        .and_then(|pe| parse_f32_tuple3(pe.args.first()?))
        .unwrap_or([0.0; 3]);
    let ax_z = ent
        .args
        .get(1)
        .and_then(|s| parse_ref(s))
        .and_then(|d| entities.get(&d))
        .and_then(|de| parse_f32_tuple3(de.args.first()?))
        .map(normalize3)
        .unwrap_or([0.0, 0.0, 1.0]);
    let ref_x = ent
        .args
        .get(2)
        .and_then(|s| parse_ref(s))
        .and_then(|d| entities.get(&d))
        .and_then(|de| parse_f32_tuple3(de.args.first()?))
        .map(normalize3);
    let (ax_x, ax_y) = build_orthonormal_basis(ax_z, ref_x);
    Some((origin, ax_x, ax_y, ax_z))
}

fn extract_ifc_profile_2d(entities: &HashMap<u32, StepEntity>, id: u32) -> Vec<[f32; 2]> {
    let Some(ent) = entities.get(&id) else {
        return Vec::new();
    };
    match ent.name.as_str() {
        "IFCRECTANGLEPROFILEDEF" if ent.args.len() >= 5 => {
            let hx = parse_f32(&ent.args[3]).unwrap_or(1.0) * 0.5;
            let hy = parse_f32(&ent.args[4]).unwrap_or(1.0) * 0.5;
            vec![[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]]
        }
        "IFCCIRCLEPROFILEDEF" if ent.args.len() >= 4 => {
            let r = parse_f32(&ent.args[3]).unwrap_or(0.5);
            (0..20)
                .map(|k| {
                    let a = (k as f32 / 20.0) * std::f32::consts::TAU;
                    [r * a.cos(), r * a.sin()]
                })
                .collect()
        }
        "IFCARBITRARYCLOSEDPROFILEDEF" if ent.args.len() >= 3 => {
            if let Some(cid) = parse_ref(&ent.args[2]) {
                if let Some(ce) = entities.get(&cid) {
                    if ce.name == "IFCPOLYLINE" && !ce.args.is_empty() {
                        return parse_ref_list(&ce.args[0])
                            .into_iter()
                            .filter_map(|pid| {
                                let pe = entities.get(&pid)?;
                                let p3 = parse_f32_tuple3(pe.args.first()?)?;
                                Some([p3[0], p3[1]])
                            })
                            .collect();
                    }
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

// ============================================================================
// TIER 2F: G-CODE / CNC / 3D PRINT TOOLPATH INTERPRETER
// ============================================================================

fn decode_gcode(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut pos = [0.0f32, 0.0, 0.0];
    let mut abs_xyz = true;
    let mut abs_e = true;
    let mut last_e = 0.0f32;
    let mut total_e = 0.0f32;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    let mut move_count = 0usize;

    let mut segs: Vec<([f32; 3], [f32; 3], bool)> = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('(') {
            continue;
        }
        let mut cmd = "";
        let mut nx = None;
        let mut ny = None;
        let mut nz = None;
        let mut ne = None;
        for tok in line.split_whitespace() {
            let b = tok.as_bytes();
            if b.is_empty() {
                continue;
            }
            match b[0].to_ascii_uppercase() {
                b'G' | b'M' => {
                    if cmd.is_empty() {
                        cmd = tok;
                    }
                }
                b'X' => nx = tok[1..].parse::<f32>().ok(),
                b'Y' => ny = tok[1..].parse::<f32>().ok(),
                b'Z' => nz = tok[1..].parse::<f32>().ok(),
                b'E' => ne = tok[1..].parse::<f32>().ok(),
                _ => {}
            }
        }
        match cmd.to_ascii_uppercase().as_str() {
            "G90" => abs_xyz = true,
            "G91" => abs_xyz = false,
            "M82" => abs_e = true,
            "M83" => abs_e = false,
            "G92" => {
                if let Some(e) = ne {
                    last_e = e;
                }
            }
            "G0" | "G00" | "G1" | "G01" | "G2" | "G02" | "G3" | "G03" => {
                let is_rapid = cmd.eq_ignore_ascii_case("G0") || cmd.eq_ignore_ascii_case("G00");
                let target = if abs_xyz {
                    [
                        nx.unwrap_or(pos[0]),
                        ny.unwrap_or(pos[1]),
                        nz.unwrap_or(pos[2]),
                    ]
                } else {
                    [
                        pos[0] + nx.unwrap_or(0.0),
                        pos[1] + ny.unwrap_or(0.0),
                        pos[2] + nz.unwrap_or(0.0),
                    ]
                };
                let mut extruding = !is_rapid;
                if let Some(e) = ne {
                    let de = if abs_e { e - last_e } else { e };
                    last_e = if abs_e { e } else { last_e + e };
                    if de > 0.0 {
                        total_e += de;
                        extruding = true;
                    } else {
                        extruding = false;
                    }
                }
                if len3(sub3(target, pos)) > 1e-4 {
                    // Map CNC/3DP Z-up into Y-up viewport space cleanly
                    let p0 = [pos[0], pos[2], -pos[1]];
                    let p1 = [target[0], target[2], -target[1]];
                    min_z = min_z.min(target[2]);
                    max_z = max_z.max(target[2]);
                    segs.push((p0, p1, extruding));
                    move_count += 1;
                }
                pos = target;
            }
            _ => {}
        }
    }

    if segs.is_empty() {
        return Err("G-Code file contained no G0/G1/G2/G3 motion moves".into());
    }

    let z_span = (max_z - min_z).max(1e-3);
    let mut edge_pos = Vec::with_capacity(segs.len() * 2);
    let mut edge_col = Vec::with_capacity(segs.len() * 2);
    let mut edge_idx = Vec::with_capacity(segs.len() * 2);

    // Cap extreme 10M-line G-code cleanly with uniform stride
    let stride = (segs.len() / 250_000).max(1);
    for (p0, p1, extruding) in segs.into_iter().step_by(stride) {
        let base = edge_pos.len() as u32;
        let col = if extruding {
            let t = ((p1[1] - min_z) / z_span).clamp(0.0, 1.0);
            [
                (60.0 + 185.0 * t) as u8,
                (235.0 - 70.0 * t) as u8,
                (140.0 + 100.0 * (1.0 - t)) as u8,
                255,
            ]
        } else {
            [70, 120, 165, 110] // Travel move in muted blue-cyan
        };
        edge_pos.push(p0);
        edge_pos.push(p1);
        edge_col.push(col);
        edge_col.push(col);
        edge_idx.push(base);
        edge_idx.push(base + 1);
    }

    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Gcode;
    model.format_label = "G-Code / CNC Toolpath".into();
    model.meshes.push(SubMesh {
        name: "Toolpath Moves".into(),
        primitive_mode: PrimitiveMode3D::Lines,
        positions: edge_pos,
        colors: edge_col,
        indices: edge_idx,
        ..Default::default()
    });
    model
        .extra_notes
        .push(("TOOLPATH MOVES".into(), format!("{} SEGMENTS", move_count)));
    if total_e > 0.0 {
        model
            .extra_notes
            .push(("EXTRUSION".into(), format!("{:.1} mm", total_e)));
    }
    model.finalize_stats();
    Ok(model)
}

// ============================================================================
// TIER 2G: 3MF (.3mf), AMF (.amf), OFF (.off), DWG, OPENSCAD & PROPRIETARY CAD
// ============================================================================

fn decode_3mf(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| format!("Invalid 3MF archive: {}", e))?;
    let mut xml_text = String::new();
    for i in 0..zip.len() {
        if let Ok(mut f) = zip.by_index(i) {
            if f.name().to_ascii_lowercase().ends_with(".model") {
                let _ = f.read_to_string(&mut xml_text);
                break;
            }
        }
    }
    if xml_text.is_empty() {
        return Err("3MF archive missing 3D/3dmodel.model".into());
    }

    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut reader = quick_xml::Reader::from_str(&xml_text);
    let mut buf = Vec::new();
    let mut obj_vert_base = 0u32;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(ref e))
            | Ok(quick_xml::events::Event::Empty(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if name.ends_with("mesh") {
                    obj_vert_base = positions.len() as u32;
                } else if name.ends_with("vertex") {
                    let (mut x, mut y, mut z) = (0.0f32, 0.0f32, 0.0f32);
                    for a in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(a.key.as_ref()).to_ascii_lowercase();
                        let v = String::from_utf8_lossy(&a.value);
                        match k.as_str() {
                            "x" => x = v.parse().unwrap_or(0.0),
                            "y" => y = v.parse().unwrap_or(0.0),
                            "z" => z = v.parse().unwrap_or(0.0),
                            _ => {}
                        }
                    }
                    positions.push([x, z, -y]);
                } else if name.ends_with("triangle") {
                    let (mut v1, mut v2, mut v3) = (0u32, 0u32, 0u32);
                    for a in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(a.key.as_ref()).to_ascii_lowercase();
                        let v = String::from_utf8_lossy(&a.value);
                        match k.as_str() {
                            "v1" => v1 = v.parse().unwrap_or(0),
                            "v2" => v2 = v.parse().unwrap_or(0),
                            "v3" => v3 = v.parse().unwrap_or(0),
                            _ => {}
                        }
                    }
                    indices.push(obj_vert_base + v1);
                    indices.push(obj_vert_base + v2);
                    indices.push(obj_vert_base + v3);
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if positions.is_empty() || indices.is_empty() {
        return Err("3MF file contained no mesh triangles".into());
    }
    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::ThreeMf;
    model.format_label = "3D Manufacturing Format (.3MF)".into();
    let mut sm = SubMesh {
        name: "3MF Printable Mesh".into(),
        primitive_mode: PrimitiveMode3D::Triangles,
        positions,
        indices,
        ..Default::default()
    };
    sm.ensure_normals();
    model.meshes.push(sm);
    add_crease_edges_if_missing(&mut model, 30.0);
    model.finalize_stats();
    Ok(model)
}

fn decode_amf(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let xml = String::from_utf8_lossy(bytes);
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut buf = Vec::new();
    let mut cur_tag = String::new();
    let mut vbuf = [0.0f32; 3];
    let mut tbuf = [0u32; 3];

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(ref e)) => {
                cur_tag = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
            }
            Ok(quick_xml::events::Event::Text(ref t)) => {
                let s = String::from_utf8_lossy(t.as_ref()).trim().to_string();
                match cur_tag.as_str() {
                    "x" => vbuf[0] = s.parse().unwrap_or(0.0),
                    "y" => vbuf[1] = s.parse().unwrap_or(0.0),
                    "z" => vbuf[2] = s.parse().unwrap_or(0.0),
                    "v1" => tbuf[0] = s.parse().unwrap_or(0),
                    "v2" => tbuf[1] = s.parse().unwrap_or(0),
                    "v3" => tbuf[2] = s.parse().unwrap_or(0),
                    _ => {}
                }
            }
            Ok(quick_xml::events::Event::End(ref e)) => {
                let end = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if end == "coordinates" {
                    positions.push([vbuf[0], vbuf[2], -vbuf[1]]);
                } else if end == "triangle" {
                    indices.extend_from_slice(&tbuf);
                }
                cur_tag.clear();
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if positions.is_empty() || indices.is_empty() {
        return Err("AMF file contained no geometry".into());
    }
    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Amf;
    model.format_label = "Additive Manufacturing Format (.AMF)".into();
    let mut sm = SubMesh {
        name: "AMF Mesh".into(),
        primitive_mode: PrimitiveMode3D::Triangles,
        positions,
        indices,
        ..Default::default()
    };
    sm.ensure_normals();
    model.meshes.push(sm);
    add_crease_edges_if_missing(&mut model, 30.0);
    model.finalize_stats();
    Ok(model)
}

fn decode_off(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty());
    let first = lines.next().ok_or("Empty OFF file")?;
    let counts_line = if first.ends_with("OFF") && first.len() <= 6 {
        lines.next().ok_or("Missing OFF header counts")?
    } else {
        first.strip_prefix("OFF").unwrap_or(first).trim()
    };
    let mut cnt = counts_line.split_whitespace();
    let nv: usize = cnt.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let nf: usize = cnt.next().and_then(|s| s.parse().ok()).unwrap_or(0);

    let mut positions = Vec::with_capacity(nv);
    for _ in 0..nv {
        let Some(l) = lines.next() else { break };
        let v: Vec<f32> = l.split_whitespace().filter_map(|s| s.parse().ok()).collect();
        if v.len() >= 3 {
            positions.push([v[0], v[1], v[2]]);
        }
    }
    let mut indices = Vec::with_capacity(nf * 3);
    for _ in 0..nf {
        let Some(l) = lines.next() else { break };
        let vals: Vec<u32> = l.split_whitespace().filter_map(|s| s.parse().ok()).collect();
        if vals.len() >= 4 {
            let n = vals[0] as usize;
            for k in 2..n.min(vals.len() - 1) {
                indices.push(vals[1]);
                indices.push(vals[k]);
                indices.push(vals[k + 1]);
            }
        }
    }
    let mut model = LoadedModel3D::default();
    model.kind = Model3DKind::Off;
    model.format_label = "Object File Format (.OFF)".into();
    let mut sm = SubMesh {
        name: "OFF Mesh".into(),
        primitive_mode: PrimitiveMode3D::Triangles,
        positions,
        indices,
        ..Default::default()
    };
    sm.ensure_normals();
    model.meshes.push(sm);
    model.finalize_stats();
    Ok(model)
}

fn decode_dwg(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    // Try LibreDWG (`dwg2dxf`) or FreeCAD bridge first
    let cached_dxf = cad_cache_path(path, "dxf");
    if cached_dxf.is_file() {
        if let Ok(b) = std::fs::read(&cached_dxf) {
            if let Ok(mut m) = decode_dxf(&b) {
                m.kind = Model3DKind::Dwg;
                m.format_label = "AutoCAD DWG (Converted)".into();
                return Ok(m);
            }
        }
    }
    if let Some(conv) = find_tool(&["dwg2dxf", "/usr/bin/dwg2dxf"]) {
        if let Ok(out) = Command::new(conv)
            .args([
                "-o",
                cached_dxf.to_string_lossy().as_ref(),
                path.to_string_lossy().as_ref(),
            ])
            .output()
        {
            if out.status.success() && cached_dxf.is_file() {
                if let Ok(b) = std::fs::read(&cached_dxf) {
                    if let Ok(mut m) = decode_dxf(&b) {
                        m.kind = Model3DKind::Dwg;
                        m.format_label = "AutoCAD DWG (LibreDWG)".into();
                        return Ok(m);
                    }
                }
            }
        }
    }
    if let Some(m) = try_occt_external_bridge(path, Model3DKind::Dwg, nearby) {
        return Ok(m);
    }
    let ver = if bytes.len() >= 6 {
        String::from_utf8_lossy(&bytes[0..6]).to_string()
    } else {
        "UNKNOWN".into()
    };
    Err(format!(
        "Binary AutoCAD DWG ({}) requires LibreDWG (`dwg2dxf`) or FreeCAD installed for geometry decoding",
        ver
    ))
}

fn decode_openscad(path: &Path, bytes: &[u8], _nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    let cached_stl = cad_cache_path(path, "stl");
    if cached_stl.is_file() {
        if let Ok(b) = std::fs::read(&cached_stl) {
            if let Ok(mut m) = decode_stl(&b) {
                m.kind = Model3DKind::OpenScad;
                m.format_label = "OpenSCAD Model (Cached)".into();
                add_crease_edges_if_missing(&mut m, 28.0);
                return Ok(m);
            }
        }
    }
    if let Some(scad) = find_tool(&[
        "openscad",
        r"C:\Program Files\OpenSCAD\openscad.exe",
        "/usr/bin/openscad",
        "/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD",
    ]) {
        if let Ok(out) = Command::new(scad)
            .args([
                "-o",
                cached_stl.to_string_lossy().as_ref(),
                path.to_string_lossy().as_ref(),
            ])
            .output()
        {
            if out.status.success() && cached_stl.is_file() {
                if let Ok(b) = std::fs::read(&cached_stl) {
                    if let Ok(mut m) = decode_stl(&b) {
                        m.kind = Model3DKind::OpenScad;
                        m.format_label = "OpenSCAD CSG Solid".into();
                        add_crease_edges_if_missing(&mut m, 28.0);
                        return Ok(m);
                    }
                }
            }
        }
    }
    let lines = String::from_utf8_lossy(bytes).lines().count();
    Err(format!(
        "OpenSCAD script ({} lines) — install OpenSCAD CLI to render live 3D CSG geometry",
        lines
    ))
}

fn decode_cad_native(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    if let Some(mut m) = try_occt_external_bridge(path, Model3DKind::CadNative, nearby) {
        add_crease_edges_if_missing(&mut m, 28.0);
        return Ok(m);
    }
    // Check if it's an ASCII DirectX .x or ACIS .sat or Parasolid .x_t with readable header
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    if ext == "OBJ" {
        return decode_obj(path, bytes, nearby);
    }
    Err(format!(
        "Proprietary CAD format (.{}, {} KB) — install FreeCAD / Assimp for automatic OCCT conversion",
        ext,
        bytes.len() / 1024
    ))
}

// ============================================================================
// GEOMETRY & TRIANGULATION MATH HELPERS
// ============================================================================

fn push_polyline_edges(
    pts: &[[f32; 3]],
    col: [u8; 4],
    edge_pos: &mut Vec<[f32; 3]>,
    edge_col: &mut Vec<[u8; 4]>,
    edge_idx: &mut Vec<u32>,
) {
    if pts.len() < 2 {
        return;
    }
    for w in pts.windows(2) {
        if len3(sub3(w[1], w[0])) < 1e-6 {
            continue;
        }
        let base = edge_pos.len() as u32;
        edge_pos.push(w[0]);
        edge_pos.push(w[1]);
        edge_col.push(col);
        edge_col.push(col);
        edge_idx.push(base);
        edge_idx.push(base + 1);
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
    let max_iters = n * n + 16;

    while rem.len() > 3 && guard < max_iters {
        guard += 1;
        let m = rem.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = rem[(i + m - 1) % m];
            let curr = rem[i];
            let next = rem[(i + 1) % m];
            let a = poly[prev];
            let b = poly[curr];
            let c = poly[next];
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
            // Degenerate/self-intersecting fallback: clip sharpest convex or first valid ear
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
    let c1 = cross_2d(a, b, p);
    let c2 = cross_2d(b, c, p);
    let c3 = cross_2d(c, a, p);
    c1 >= -1e-6 && c2 >= -1e-6 && c3 >= -1e-6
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
    // Newell's method for robust polygon normal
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

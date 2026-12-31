use crate::detector::Model3DKind;
use base64::Engine as _;
use flate2::read::{GzDecoder, ZlibDecoder};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimitiveMode3D {
    Triangles,
    Lines,
    Points,
}

impl Default for PrimitiveMode3D {
    fn default() -> Self {
        Self::Triangles
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode3D {
    Opaque,
    Mask(f32),
    Blend,
}

impl Default for AlphaMode3D {
    fn default() -> Self {
        Self::Opaque
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TexTransform3D {
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: [f32; 2],
    pub tex_coord: u8,
}

impl Default for TexTransform3D {
    fn default() -> Self {
        Self {
            offset: [0.0, 0.0],
            rotation: 0.0,
            scale: [1.0, 1.0],
            tex_coord: 0,
        }
    }
}

impl TexTransform3D {
    #[inline]
    pub fn apply(&self, uv: [f32; 2]) -> [f32; 2] {
        let sx = uv[0] * self.scale[0];
        let sy = uv[1] * self.scale[1];
        if self.rotation.abs() > 1e-6 {
            let (s, c) = self.rotation.sin_cos();
            [
                c * sx + s * sy + self.offset[0],
                -s * sx + c * sy + self.offset[1],
            ]
        } else {
            [sx + self.offset[0], sy + self.offset[1]]
        }
    }
}

/// One renderable sub-mesh (triangle list, line segments, or point set).
#[derive(Clone, Default)]
pub struct SubMesh {
    pub name: String,
    pub primitive_mode: PrimitiveMode3D,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Optional per-index-corner auto-smoothed normals (parallel to `indices`).
    /// Computed via angle-based crease splitting without duplicating vertices.
    pub corner_normals: Vec<[f32; 3]>,
    pub has_authored_normals: bool,
    pub uvs: Vec<[f32; 2]>,
    pub uvs1: Vec<[f32; 2]>,
    pub colors: Vec<[u8; 4]>,
    pub indices: Vec<u32>,
    pub material_idx: Option<usize>,
    pub node_idx: Option<usize>,
    pub skin_idx: Option<usize>,
    pub skin_joints: Vec<[u16; 4]>,
    pub skin_weights: Vec<[f32; 4]>,
    /// Optional vertex-morph keyframe positions (e.g. Quake MD2 animations).
    pub morph_frames: Vec<Vec<[f32; 3]>>,
    /// glTF morph target delta positions (one Vec<[f32; 3]> per target).
    pub morph_targets: Vec<Vec<[f32; 3]>>,
    /// glTF default morph weights.
    pub morph_weights: Vec<f32>,
    /// Optional per-vertex surface/face ID (e.g., STEP B-Rep ADVANCED_FACE IDs).
    /// Enables per-surface Random Color shading in STEP Surface Based mode.
    pub surface_ids: Vec<u32>,
}

impl SubMesh {
    pub fn ensure_normals(&mut self) {
        if self.normals.len() == self.positions.len() && !self.normals.is_empty() {
            self.has_authored_normals = true;
            return;
        }
        self.has_authored_normals = false;
        let n = self.positions.len();
        self.normals = vec![[0.0, 0.0, 0.0]; n];
        if self.primitive_mode == PrimitiveMode3D::Triangles {
            for tri in self.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 >= n || i1 >= n || i2 >= n {
                    continue;
                }
                let p0 = self.positions[i0];
                let p1 = self.positions[i1];
                let p2 = self.positions[i2];
                let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
                let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
                let cn = [
                    e1[1] * e2[2] - e1[2] * e2[1],
                    e1[2] * e2[0] - e1[0] * e2[2],
                    e1[0] * e2[1] - e1[1] * e2[0],
                ];
                for &idx in &[i0, i1, i2] {
                    self.normals[idx][0] += cn[0];
                    self.normals[idx][1] += cn[1];
                    self.normals[idx][2] += cn[2];
                }
            }
        }
        for v in &mut self.normals {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if len > 1e-6 {
                v[0] /= len;
                v[1] /= len;
                v[2] /= len;
            } else {
                *v = [0.0, 1.0, 0.0];
            }
        }
        // Automatically generate crease-angle smoothed corner normals (45 deg) for un-authored meshes
        if self.primitive_mode == PrimitiveMode3D::Triangles && self.indices.len() >= 3 {
            self.recompute_auto_smooth_normals(45.0);
        }
    }

    /// Recompute per-corner normals using auto angle-based smoothing (`angle_deg` in 0..=180).
    /// Adjacent faces meeting at an angle <= `angle_deg` are smoothly averaged; sharper creases stay crisp.
    pub fn recompute_auto_smooth_normals(&mut self, angle_deg: f32) {
        if self.primitive_mode != PrimitiveMode3D::Triangles || self.indices.len() < 3 {
            self.corner_normals.clear();
            return;
        }
        let n_verts = self.positions.len();
        let n_tris = self.indices.len() / 3;
        if n_tris == 0 || n_verts == 0 {
            self.corner_normals.clear();
            return;
        }

        let cos_thresh = angle_deg.clamp(0.0, 180.0).to_radians().cos();

        // Compute face normals (unit) and area weights
        let mut face_nrm: Vec<[f32; 3]> = Vec::with_capacity(n_tris);
        let mut face_area_nrm: Vec<[f32; 3]> = Vec::with_capacity(n_tris);
        // Group triangles by quantized vertex position so seam-duplicated vertices still smooth cleanly!
        let mut pos_map: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::with_capacity(n_verts);

        for t in 0..n_tris {
            let i0 = self.indices[t * 3] as usize;
            let i1 = self.indices[t * 3 + 1] as usize;
            let i2 = self.indices[t * 3 + 2] as usize;
            if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
                face_nrm.push([0.0, 1.0, 0.0]);
                face_area_nrm.push([0.0, 0.0, 0.0]);
                continue;
            }
            let p0 = self.positions[i0];
            let p1 = self.positions[i1];
            let p2 = self.positions[i2];
            let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let cn = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let len = (cn[0] * cn[0] + cn[1] * cn[1] + cn[2] * cn[2]).sqrt();
            let un = if len > 1e-8 {
                [cn[0] / len, cn[1] / len, cn[2] / len]
            } else {
                [0.0, 1.0, 0.0]
            };
            face_nrm.push(un);
            face_area_nrm.push(cn);

            for &vi in &[i0, i1, i2] {
                let p = self.positions[vi];
                let key = (
                    (p[0] * 10000.0).round() as i64,
                    (p[1] * 10000.0).round() as i64,
                    (p[2] * 10000.0).round() as i64,
                );
                pos_map.entry(key).or_default().push(t);
            }
        }

        self.corner_normals = vec![[0.0, 1.0, 0.0]; n_tris * 3];
        for t in 0..n_tris {
            let fn0 = face_nrm[t];
            for c in 0..3 {
                let vi = self.indices[t * 3 + c] as usize;
                if vi >= n_verts {
                    continue;
                }
                if angle_deg <= 0.5 {
                    self.corner_normals[t * 3 + c] = fn0;
                    continue;
                }
                let p = self.positions[vi];
                let key = (
                    (p[0] * 10000.0).round() as i64,
                    (p[1] * 10000.0).round() as i64,
                    (p[2] * 10000.0).round() as i64,
                );
                let mut acc = face_area_nrm[t];
                if let Some(adj) = pos_map.get(&key) {
                    for &ot in adj {
                        if ot == t {
                            continue;
                        }
                        let fn1 = face_nrm[ot];
                        let d = fn0[0] * fn1[0] + fn0[1] * fn1[1] + fn0[2] * fn1[2];
                        if d >= cos_thresh {
                            let an = face_area_nrm[ot];
                            acc[0] += an[0];
                            acc[1] += an[1];
                            acc[2] += an[2];
                        }
                    }
                }
                let len = (acc[0] * acc[0] + acc[1] * acc[1] + acc[2] * acc[2]).sqrt();
                self.corner_normals[t * 3 + c] = if len > 1e-8 {
                    [acc[0] / len, acc[1] / len, acc[2] / len]
                } else {
                    fn0
                };
            }
        }
    }
}

#[derive(Clone)]
pub struct Material3D {
    pub name: String,
    pub base_color: [f32; 4],
    pub diffuse_tex: Option<usize>,
    pub base_color_tf: TexTransform3D,
    pub metallic: f32,
    pub roughness: f32,
    pub metallic_roughness_tex: Option<usize>,
    pub mr_tf: TexTransform3D,
    pub normal_tex: Option<usize>,
    pub normal_scale: f32,
    pub normal_tf: TexTransform3D,
    pub occlusion_tex: Option<usize>,
    pub occlusion_strength: f32,
    pub occlusion_tf: TexTransform3D,
    pub emissive_factor: [f32; 3],
    pub emissive_tex: Option<usize>,
    pub emissive_tf: TexTransform3D,
    pub alpha_mode: AlphaMode3D,
    pub double_sided: bool,
    pub unlit: bool,
}

impl Default for Material3D {
    fn default() -> Self {
        Self {
            name: "Default Material".into(),
            base_color: [0.85, 0.87, 0.90, 1.0],
            diffuse_tex: None,
            base_color_tf: TexTransform3D::default(),
            metallic: 0.0,
            roughness: 0.65,
            metallic_roughness_tex: None,
            mr_tf: TexTransform3D::default(),
            normal_tex: None,
            normal_scale: 1.0,
            normal_tf: TexTransform3D::default(),
            occlusion_tex: None,
            occlusion_strength: 1.0,
            occlusion_tf: TexTransform3D::default(),
            emissive_factor: [0.0, 0.0, 0.0],
            emissive_tex: None,
            emissive_tf: TexTransform3D::default(),
            alpha_mode: AlphaMode3D::Opaque,
            double_sided: false,
            unlit: false,
        }
    }
}

pub const WRAP_REPEAT: u32 = 10497;
pub const WRAP_CLAMP_TO_EDGE: u32 = 33071;
pub const WRAP_MIRRORED_REPEAT: u32 = 33648;

#[derive(Clone)]
pub struct Texture3D {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub source: String,
    pub wrap_s: u32,
    pub wrap_t: u32,
}

impl Texture3D {
    #[inline]
    fn wrap_coord(v: f32, mode: u32) -> f32 {
        match mode {
            WRAP_CLAMP_TO_EDGE => v.clamp(0.0, 1.0),
            WRAP_MIRRORED_REPEAT => {
                let m = v.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
            _ => v.rem_euclid(1.0),
        }
    }

    #[inline]
    pub fn sample(&self, u: f32, v: f32) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.rgba.len() < 4 {
            return [255, 255, 255, 255];
        }
        let u = Self::wrap_coord(u, self.wrap_s);
        let v = Self::wrap_coord(v, self.wrap_t);
        let x = ((u * (self.width - 1) as f32) as u32).min(self.width - 1);
        let y = ((v * (self.height - 1) as f32) as u32).min(self.height - 1);
        let idx = ((y * self.width + x) * 4) as usize;
        if idx + 3 < self.rgba.len() {
            [
                self.rgba[idx],
                self.rgba[idx + 1],
                self.rgba[idx + 2],
                self.rgba[idx + 3],
            ]
        } else {
            [255, 255, 255, 255]
        }
    }

    /// Bilinear texture sampling returning normalized [0..1] RGBA.
    #[inline]
    pub fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 || self.rgba.len() < 4 {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let u = Self::wrap_coord(u, self.wrap_s);
        let v = Self::wrap_coord(v, self.wrap_t);
        let fx = u * (self.width.saturating_sub(1)) as f32;
        let fy = v * (self.height.saturating_sub(1)) as f32;
        let x0 = (fx.floor() as u32).min(self.width - 1);
        let y0 = (fy.floor() as u32).min(self.height - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let fetch = |x: u32, y: u32| -> [f32; 4] {
            let idx = ((y * self.width + x) * 4) as usize;
            if idx + 3 < self.rgba.len() {
                [
                    self.rgba[idx] as f32 * (1.0 / 255.0),
                    self.rgba[idx + 1] as f32 * (1.0 / 255.0),
                    self.rgba[idx + 2] as f32 * (1.0 / 255.0),
                    self.rgba[idx + 3] as f32 * (1.0 / 255.0),
                ]
            } else {
                [1.0, 1.0, 1.0, 1.0]
            }
        };

        let c00 = fetch(x0, y0);
        let c10 = fetch(x1, y0);
        let c01 = fetch(x0, y1);
        let c11 = fetch(x1, y1);
        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;
        [
            c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11,
            c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11,
            c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11,
            c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11,
        ]
    }
}

/// Full-color 3D Gaussian Splat point.
#[derive(Clone, Copy)]
pub struct GaussianSplat {
    pub pos: [f32; 3],
    pub scale: [f32; 3],
    pub rot: [f32; 4], // xyzw
    pub color: [u8; 3],
    pub alpha: f32,
}

#[derive(Clone)]
pub struct SceneNode3D {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_t: [f32; 3],
    pub rest_r: [f32; 4], // xyzw
    pub rest_s: [f32; 3],
    /// Exact column-major 4x4 local matrix when authored as a raw matrix in glTF (Godot-faithful: preserves shear & negative scale).
    pub local_matrix: Option<[[f32; 4]; 4]>,
    pub is_joint: bool,
}

#[derive(Clone)]
pub struct Skin3D {
    pub joints: Vec<usize>,
    pub inverse_bind_matrices: Vec<[[f32; 4]; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimInterpolation3D {
    Linear,
    Step,
    CubicSpline,
}

impl Default for AnimInterpolation3D {
    fn default() -> Self {
        Self::Linear
    }
}

#[derive(Clone)]
pub enum AnimProperty {
    Translation(Vec<[f32; 3]>),
    Rotation(Vec<[f32; 4]>), // xyzw
    Scale(Vec<[f32; 3]>),
    /// Flat morph target weight array + target_count per keyframe.
    MorphWeights(Vec<f32>, usize),
}

#[derive(Clone)]
pub struct AnimChannel3D {
    pub node_idx: usize,
    pub times: Vec<f32>,
    pub interp: AnimInterpolation3D,
    pub property: AnimProperty,
}

#[derive(Clone)]
pub struct AnimationClip3D {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<AnimChannel3D>,
    /// For vertex-morph animations (MD2): (start_frame, end_frame, fps).
    pub morph_range: Option<(usize, usize, f32)>,
}

/// Complete decoded 3D model, scene, animation, or Gaussian splat cloud.
pub struct LoadedModel3D {
    pub kind: Model3DKind,
    pub format_label: String,
    pub meshes: Vec<SubMesh>,
    pub materials: Vec<Material3D>,
    pub textures: Vec<Texture3D>,
    pub nearby_textures: Vec<PathBuf>,
    pub splats: Vec<GaussianSplat>,
    pub nodes: Vec<SceneNode3D>,
    pub skins: Vec<Skin3D>,
    pub animations: Vec<AnimationClip3D>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub center: [f32; 3],
    pub radius: f32,
    pub extra_notes: Vec<(String, String)>,
    pub decode_notice: Option<String>,
}

impl Default for LoadedModel3D {
    fn default() -> Self {
        Self {
            kind: Model3DKind::Obj,
            format_label: String::new(),
            meshes: Vec::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            nearby_textures: Vec::new(),
            splats: Vec::new(),
            nodes: Vec::new(),
            skins: Vec::new(),
            animations: Vec::new(),
            bounds_min: [-1.0, -1.0, -1.0],
            bounds_max: [1.0, 1.0, 1.0],
            center: [0.0, 0.0, 0.0],
            radius: 1.0,
            extra_notes: Vec::new(),
            decode_notice: None,
        }
    }
}

impl LoadedModel3D {
    pub fn total_vertices(&self) -> usize {
        self.meshes.iter().map(|m| m.positions.len()).sum()
    }

    pub fn total_triangles(&self) -> usize {
        self.meshes
            .iter()
            .filter(|m| m.primitive_mode == PrimitiveMode3D::Triangles)
            .map(|m| m.indices.len() / 3)
            .sum()
    }

    pub fn is_gaussian_splat(&self) -> bool {
        !self.splats.is_empty()
    }

    pub fn has_skeleton(&self) -> bool {
        self.nodes.iter().any(|n| n.is_joint) || self.nodes.len() > 1
    }

    pub fn bone_count(&self) -> usize {
        let j = self.nodes.iter().filter(|n| n.is_joint).count();
        if j > 0 { j } else { self.nodes.len() }
    }

    pub fn has_textures(&self) -> bool {
        !self.textures.is_empty()
    }

    /// Recompute auto-smooth corner normals across all triangle meshes with the given crease angle.
    pub fn apply_auto_smooth(&mut self, angle_deg: f32) {
        for m in &mut self.meshes {
            m.recompute_auto_smooth_normals(angle_deg);
        }
    }

    /// Clear auto-smooth overrides so meshes with authored normals use their original normals.
    pub fn clear_auto_smooth(&mut self) {
        for m in &mut self.meshes {
            if m.has_authored_normals {
                m.corner_normals.clear();
            }
        }
    }

    /// Alias for `compute_bounds`, used by primitive preview builders.
    pub fn recompute_bounds(&mut self) {
        self.compute_bounds();
    }

    /// Recompute bounds and finalize derived statistics after CAD/mesh decoding.
    pub fn finalize_stats(&mut self) {
        self.compute_bounds();
    }

    pub fn compute_bounds(&mut self) {
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        let mut any = false;

        // Evaluate rest-pose node world matrices so scaled / hierarchical glTF scenes frame accurately!
        let rest_world = evaluate_rest_world_mats(&self.nodes);

        for m in &self.meshes {
            let wm = m
                .node_idx
                .and_then(|ni| rest_world.get(ni).copied())
                .unwrap_or(MAT4_ID);
            let skin_mats: Option<Vec<[[f32; 4]; 4]>> = m.skin_idx.and_then(|si| {
                self.skins.get(si).map(|sk| {
                    sk.joints
                        .iter()
                        .enumerate()
                        .map(|(ji, &jn)| {
                            let jw = rest_world.get(jn).copied().unwrap_or(MAT4_ID);
                            let ibm = sk.inverse_bind_matrices.get(ji).copied().unwrap_or(MAT4_ID);
                            mat4_mul(jw, ibm)
                        })
                        .collect()
                })
            });
            for (vi, &raw_p) in m.positions.iter().enumerate() {
                let p = if let Some(ref smats) = skin_mats {
                    if let (Some(&j4), Some(&w4)) = (m.skin_joints.get(vi), m.skin_weights.get(vi)) {
                        let mut acc = [0.0f32; 3];
                        let mut wsum = 0.0f32;
                        for k in 0..4 {
                            let w = w4[k];
                            if w > 1e-6 {
                                if let Some(jm) = smats.get(j4[k] as usize) {
                                    let tp = mat4_mul_point(jm, raw_p);
                                    acc[0] += tp[0] * w;
                                    acc[1] += tp[1] * w;
                                    acc[2] += tp[2] * w;
                                    wsum += w;
                                }
                            }
                        }
                        if wsum > 1e-5 { [acc[0] / wsum, acc[1] / wsum, acc[2] / wsum] } else { raw_p }
                    } else {
                        raw_p
                    }
                } else {
                    mat4_mul_point(&wm, raw_p)
                };
                if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
                    for k in 0..3 {
                        bmin[k] = bmin[k].min(p[k]);
                        bmax[k] = bmax[k].max(p[k]);
                    }
                    any = true;
                }
            }
        }
        for s in &self.splats {
            let p = s.pos;
            if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
                for k in 0..3 {
                    bmin[k] = bmin[k].min(p[k]);
                    bmax[k] = bmax[k].max(p[k]);
                }
                any = true;
            }
        }
        if !any && !self.nodes.is_empty() {
            for wm in &rest_world {
                let p = [wm[3][0], wm[3][1], wm[3][2]];
                if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
                    for k in 0..3 {
                        bmin[k] = bmin[k].min(p[k]);
                        bmax[k] = bmax[k].max(p[k]);
                    }
                    any = true;
                }
            }
        }

        if !any {
            self.bounds_min = [-1.0, -1.0, -1.0];
            self.bounds_max = [1.0, 1.0, 1.0];
            self.center = [0.0, 0.0, 0.0];
            self.radius = 1.732;
            return;
        }

        self.bounds_min = bmin;
        self.bounds_max = bmax;
        self.center = [
            0.5 * (bmin[0] + bmax[0]),
            0.5 * (bmin[1] + bmax[1]),
            0.5 * (bmin[2] + bmax[2]),
        ];
        let dx = bmax[0] - bmin[0];
        let dy = bmax[1] - bmin[1];
        let dz = bmax[2] - bmin[2];
        self.radius = (0.5 * (dx * dx + dy * dy + dz * dz).sqrt()).max(0.01);
    }

    /// Load a texture file from disk and append it to `self.textures`, returning its index.
    pub fn load_external_texture(&mut self, path: &Path) -> Option<usize> {
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("texture")
            .to_string();
        if let Some(pos) = self.textures.iter().position(|t| t.source == path.to_string_lossy()) {
            return Some(pos);
        }
        let img = image::open(path).ok()?;
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        let idx = self.textures.len();
        self.textures.push(Texture3D {
            name: label,
            width: w,
            height: h,
            rgba: rgba.into_raw(),
            source: path.to_string_lossy().to_string(),
            wrap_s: WRAP_REPEAT,
            wrap_t: WRAP_REPEAT,
        });
        Some(idx)
    }
}

pub fn evaluate_rest_world_mats(nodes: &[SceneNode3D]) -> Vec<[[f32; 4]; 4]> {
    let n = nodes.len();
    if n == 0 {
        return Vec::new();
    }
    let mut world = vec![MAT4_ID; n];
    let mut done = vec![false; n];
    fn resolve(
        i: usize,
        nodes: &[SceneNode3D],
        world: &mut [[[f32; 4]; 4]],
        done: &mut [bool],
        depth: usize,
    ) {
        if done[i] || depth > 128 {
            return;
        }
        let nd = &nodes[i];
        let local = nd.local_matrix.unwrap_or_else(|| trs_to_mat4(nd.rest_t, nd.rest_r, nd.rest_s));
        if let Some(p) = nd.parent {
            if p < nodes.len() && p != i {
                resolve(p, nodes, world, done, depth + 1);
                world[i] = mat4_mul(world[p], local);
            } else {
                world[i] = local;
            }
        } else {
            world[i] = local;
        }
        done[i] = true;
    }
    for i in 0..n {
        resolve(i, nodes, &mut world, &mut done, 0);
    }
    world
}

/// Top-level entry point for decoding any Section (4) 3D model, scene, animation, or Gaussian Splat.
pub fn decode_step_with_algorithm(
    path: &Path,
    bytes: &[u8],
    model_based: bool,
) -> Result<LoadedModel3D, String> {
    let nearby = discover_nearby_textures(path);
    let mut model = crate::viewers::cad_decode::decode_step_with_algo(path, bytes, model_based, &nearby)?;
    model.compute_bounds();
    Ok(model)
}

pub fn decode_model3d_file(path: &Path, bytes: &[u8], kind: Model3DKind) -> Result<LoadedModel3D, String> {
    let nearby = discover_nearby_textures(path);

    let mut model = match kind {
        Model3DKind::Glb | Model3DKind::Gltf => decode_gltf(path, bytes, kind, &nearby)?,
        Model3DKind::Obj => decode_obj(path, bytes, &nearby)?,
        Model3DKind::Mtl => decode_mtl_preview(path, bytes, &nearby),
        Model3DKind::Stl => decode_stl(bytes)?,
        Model3DKind::Ply => decode_ply(bytes)?,
        Model3DKind::Splat => decode_splat(bytes)?,
        Model3DKind::Spz => decode_spz(bytes)?,
        Model3DKind::Ksplat => decode_ksplat(bytes)?,
        Model3DKind::Fbx => decode_fbx(path, bytes, &nearby)?,
        Model3DKind::ThreeDs => decode_3ds(path, bytes, &nearby)?,
        Model3DKind::Collada => decode_dae(path, bytes, &nearby)?,
        Model3DKind::Bvh => decode_bvh(bytes)?,
        Model3DKind::Md2 => decode_md2(path, bytes, &nearby)?,
        Model3DKind::Smd => decode_smd(bytes)?,
        Model3DKind::X3d | Model3DKind::Vrml => decode_x3d_vrml(bytes, kind)?,
        Model3DKind::Usd | Model3DKind::Usdz => decode_usd(path, bytes, kind, &nearby)?,
        Model3DKind::LightWave => decode_lwo(bytes)?,
        Model3DKind::Step
        | Model3DKind::Iges
        | Model3DKind::Brep
        | Model3DKind::Dxf
        | Model3DKind::Dwg
        | Model3DKind::Ifc
        | Model3DKind::ThreeMf
        | Model3DKind::Amf
        | Model3DKind::Off
        | Model3DKind::Vrm
        | Model3DKind::Gcode
        | Model3DKind::OpenScad
        | Model3DKind::FreeCad
        | Model3DKind::CadNative => {
            crate::viewers::cad_decode::decode_cad_file(path, bytes, kind, &nearby)?
        }
        _ => decode_generic_3d(path, bytes, kind),
    };

    model.nearby_textures = nearby;

    // Auto-attach a matching nearby texture if the model has UVs but zero loaded textures
    if model.textures.is_empty()
        && !model.nearby_textures.is_empty()
        && model.meshes.iter().any(|m| !m.uvs.is_empty())
    {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let best = pick_best_nearby_texture(&model.nearby_textures, &stem);
        if let Some(tex_path) = best {
            if let Some(tid) = model.load_external_texture(&tex_path) {
                if model.materials.is_empty() {
                    model.materials.push(Material3D {
                        name: "Auto-Detected Material".into(),
                        base_color: [1.0, 1.0, 1.0, 1.0],
                        diffuse_tex: Some(tid),
                        ..Default::default()
                    });
                } else if model.materials[0].diffuse_tex.is_none() {
                    model.materials[0].diffuse_tex = Some(tid);
                }
                for m in &mut model.meshes {
                    if m.material_idx.is_none() {
                        m.material_idx = Some(0);
                    }
                }
                model.extra_notes.push((
                    "AUTO TEXTURE".into(),
                    tex_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("found")
                        .to_string(),
                ));
            }
        }
    }

    for m in &mut model.meshes {
        m.ensure_normals();
    }
    model.compute_bounds();
    Ok(model)
}

// ============================================================================
// Nearby Folder Texture Auto-Discovery & URI Percent-Decoding
// ============================================================================

const TEX_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "tga", "bmp", "tif", "tiff"];

fn percent_decode_uri(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_data_uri(uri: &str) -> Option<Vec<u8>> {
    if !uri.starts_with("data:") {
        return None;
    }
    let comma = uri.find(',')?;
    let header = &uri[5..comma];
    let payload = &uri[comma + 1..];
    if header.contains(";base64") {
        let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD.decode(cleaned).ok()
    } else {
        Some(percent_decode_uri(payload).into_bytes())
    }
}

pub fn discover_nearby_textures(model_path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let Some(parent) = model_path.parent() else {
        return found;
    };

    let mut search_dirs = vec![parent.to_path_buf()];
    for sub in [
        "textures",
        "Textures",
        "texture",
        "Texture",
        "tex",
        "Tex",
        "maps",
        "Maps",
        "materials",
        "Materials",
        "images",
        "Images",
        "assets",
        "Assets",
    ] {
        let p = parent.join(sub);
        if p.is_dir() {
            search_dirs.push(p);
        }
    }
    if let Some(grand) = parent.parent() {
        for sub in ["textures", "Textures", "maps", "Maps", "materials", "Materials"] {
            let p = grand.join(sub);
            if p.is_dir() {
                search_dirs.push(p);
            }
        }
    }

    for dir in search_dirs {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if TEX_EXTS.contains(&ext.as_str()) && seen.insert(p.clone()) {
                    found.push(p);
                    if found.len() >= 48 {
                        return found;
                    }
                }
            }
        }
    }
    found.sort();
    found
}

fn find_matching_texture(ref_name: &str, model_dir: &Path, nearby: &[PathBuf]) -> Option<PathBuf> {
    let decoded = percent_decode_uri(ref_name);
    let clean = decoded.trim().trim_matches('"').replace('\\', "/");
    if clean.is_empty() {
        return None;
    }
    let direct = model_dir.join(&clean);
    if direct.is_file() {
        return Some(direct);
    }
    let fname = Path::new(&clean)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&clean)
        .to_ascii_lowercase();
    let fstem = Path::new(&clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&clean)
        .to_ascii_lowercase();

    for cand in nearby {
        if let Some(n) = cand.file_name().and_then(|s| s.to_str()) {
            if n.to_ascii_lowercase() == fname {
                return Some(cand.clone());
            }
        }
    }
    for cand in nearby {
        if let Some(st) = cand.file_stem().and_then(|s| s.to_str()) {
            if st.to_ascii_lowercase() == fstem {
                return Some(cand.clone());
            }
        }
    }
    None
}

fn pick_best_nearby_texture(nearby: &[PathBuf], model_stem: &str) -> Option<PathBuf> {
    let mut best: Option<(i32, PathBuf)> = None;
    for p in nearby {
        let name = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.contains("normal")
            || name.contains("_nrm")
            || name.contains("rough")
            || name.contains("metal")
            || name.contains("bump")
            || name.contains("_ao")
            || name.contains("height")
            || name.contains("spec")
            || name.contains("opacity")
        {
            continue;
        }
        let mut score = 10;
        if !model_stem.is_empty() && name.contains(model_stem) {
            score += 40;
        }
        if name.contains("albedo")
            || name.contains("basecolor")
            || name.contains("base_color")
            || name.contains("diffuse")
            || name.contains("color")
            || name.contains("_col")
            || name.contains("_diff")
        {
            score += 30;
        }
        if best.as_ref().map_or(true, |(bs, _)| score > *bs) {
            best = Some((score, p.clone()));
        }
    }
    best.map(|(_, p)| p)
}

// ============================================================================
// 1. Khronos glTF 2.0 / GLB Production Decoder
//    - Resilient non-validating load (never fails on extensionsUsed/exotic images)
//    - Percent-decoded & Unicode URIs (BoxWithSpaces, Unicode❤♻Test)
//    - All 7 Primitive Modes (Triangles/Strip/Fan, Lines/Loop/Strip, Points)
//    - Full PBR (MetalRough + SpecGloss + Unlit + Emissive + Occlusion + Normal + AlphaMode)
//    - KHR_texture_transform + TEXCOORD_0/1 + Wrap Modes + Morph Targets + Step/Linear/CubicSpline
// ============================================================================

fn extract_tex_tf(info: &gltf::texture::Info<'_>) -> TexTransform3D {
    let mut tf = TexTransform3D {
        tex_coord: info.tex_coord().min(1) as u8,
        ..Default::default()
    };
    if let Some(t) = info.texture_transform() {
        tf.offset = t.offset();
        tf.rotation = t.rotation();
        tf.scale = t.scale();
        if let Some(tc) = t.tex_coord() {
            tf.tex_coord = tc.min(1) as u8;
        }
    }
    tf
}

pub(crate) fn decode_gltf(
    path: &Path,
    bytes: &[u8],
    kind: Model3DKind,
    nearby: &[PathBuf],
) -> Result<LoadedModel3D, String> {
    let gltf_data = gltf::Gltf::from_slice_without_validation(bytes)
        .map_err(|e| format!("glTF/GLB parse error: {}", e))?;
    let doc = gltf_data.document;
    let blob = gltf_data.blob;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

    // 1. Resilient buffer loading (GLB binary blob, base64 data URIs, percent-decoded external .bin)
    let mut buffers: Vec<Vec<u8>> = Vec::new();
    for buf in doc.buffers() {
        let data = match buf.source() {
            gltf::buffer::Source::Bin => blob.clone().unwrap_or_default(),
            gltf::buffer::Source::Uri(uri) => {
                if let Some(d) = decode_data_uri(uri) {
                    d
                } else {
                    let dec = percent_decode_uri(uri).replace('\\', "/");
                    std::fs::read(base_dir.join(&dec))
                        .or_else(|_| std::fs::read(base_dir.join(uri)))
                        .unwrap_or_default()
                }
            }
        };
        buffers.push(data);
    }

    // 2. Resilient image/texture decoding (per glTF texture, preserving sampler wrap modes)
    let mut decoded_images: Vec<Option<(u32, u32, Vec<u8>, String)>> = Vec::new();
    let mut skipped_images = 0usize;
    for (idx, img) in doc.images().enumerate() {
        let (raw_bytes, src_label): (Option<Vec<u8>>, String) = match img.source() {
            gltf::image::Source::View { view, .. } => {
                let b_idx = view.buffer().index();
                let start = view.offset();
                let end = start + view.length();
                let slice = buffers
                    .get(b_idx)
                    .and_then(|b| b.get(start..end))
                    .map(|s| s.to_vec());
                (slice, format!("EMBEDDED #{}", idx + 1))
            }
            gltf::image::Source::Uri { uri, .. } => {
                if let Some(d) = decode_data_uri(uri) {
                    (Some(d), format!("DATA URI #{}", idx + 1))
                } else {
                    let dec = percent_decode_uri(uri).replace('\\', "/");
                    let found = std::fs::read(base_dir.join(&dec))
                        .or_else(|_| std::fs::read(base_dir.join(uri)))
                        .ok()
                        .or_else(|| {
                            find_matching_texture(uri, base_dir, nearby)
                                .and_then(|p| std::fs::read(p).ok())
                        });
                    (found, dec)
                }
            }
        };

        let decoded = raw_bytes.and_then(|raw| {
            image::load_from_memory(&raw).ok().map(|dyn_img| {
                let rgba = dyn_img.to_rgba8();
                let (w, h) = rgba.dimensions();
                (w, h, rgba.into_raw(), src_label.clone())
            })
        });
        if decoded.is_none() {
            skipped_images += 1;
        }
        decoded_images.push(decoded);
    }

    // Build textures table indexed by glTF texture index so wrap_s/wrap_t match each sampler
    let mut textures: Vec<Texture3D> = Vec::new();
    let mut tex_index_map: Vec<Option<usize>> = Vec::new();
    for (t_idx, tex) in doc.textures().enumerate() {
        let Some(img_src) = tex.source() else { tex_index_map.push(None); continue; };
        let img_idx = img_src.index();
        let sampler = tex.sampler();
        let wrap_s = sampler.wrap_s().as_gl_enum();
        let wrap_t = sampler.wrap_t().as_gl_enum();
        if let Some(Some((w, h, rgba, src))) = decoded_images.get(img_idx) {
            let out_idx = textures.len();
            textures.push(Texture3D {
                name: tex
                    .name()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("Texture #{}", t_idx + 1)),
                width: *w,
                height: *h,
                rgba: rgba.clone(),
                source: src.clone(),
                wrap_s,
                wrap_t,
            });
            tex_index_map.push(Some(out_idx));
        } else {
            tex_index_map.push(None);
        }
    }
    let resolve_tex = |t_idx: usize| -> Option<usize> {
        tex_index_map.get(t_idx).copied().flatten()
    };

    // 3. Full PBR Materials (MetalRough + SpecGloss + Unlit + Emissive + Occlusion + Normal + AlphaMode)
    let mut materials = Vec::new();
    for (idx, mat) in doc.materials().enumerate() {
        let pbr = mat.pbr_metallic_roughness();
        let mut base_color = pbr.base_color_factor();
        let mut diffuse_tex = pbr
            .base_color_texture()
            .and_then(|info| resolve_tex(info.texture().index()));
        let mut base_color_tf = pbr
            .base_color_texture()
            .map(|info| extract_tex_tf(&info))
            .unwrap_or_default();
        let mut metallic = pbr.metallic_factor();
        let mut roughness = pbr.roughness_factor();

        // KHR_materials_pbrSpecularGlossiness fallback
        if let Some(sg) = mat.pbr_specular_glossiness() {
            base_color = sg.diffuse_factor();
            if let Some(info) = sg.diffuse_texture() {
                diffuse_tex = resolve_tex(info.texture().index());
                base_color_tf = extract_tex_tf(&info);
            }
            let spec = sg.specular_factor();
            let spec_max = spec[0].max(spec[1]).max(spec[2]);
            metallic = ((spec_max - 0.04) / 0.96).clamp(0.0, 1.0);
            roughness = (1.0 - sg.glossiness_factor()).clamp(0.05, 1.0);
        }

        let metallic_roughness_tex = pbr
            .metallic_roughness_texture()
            .and_then(|info| resolve_tex(info.texture().index()));
        let mr_tf = pbr
            .metallic_roughness_texture()
            .map(|info| extract_tex_tf(&info))
            .unwrap_or_default();

        let (normal_tex, normal_scale, normal_tf) = if let Some(ninfo) = mat.normal_texture() {
            let tf = TexTransform3D {
                tex_coord: ninfo.tex_coord().min(1) as u8,
                ..Default::default()
            };
            (resolve_tex(ninfo.texture().index()), ninfo.scale(), tf)
        } else {
            (None, 1.0, TexTransform3D::default())
        };

        let (occlusion_tex, occlusion_strength, occlusion_tf) =
            if let Some(oinfo) = mat.occlusion_texture() {
                let tf = TexTransform3D {
                    tex_coord: oinfo.tex_coord().min(1) as u8,
                    ..Default::default()
                };
                (resolve_tex(oinfo.texture().index()), oinfo.strength(), tf)
            } else {
                (None, 1.0, TexTransform3D::default())
            };

        let em_strength = mat.emissive_strength().unwrap_or(1.0);
        let ef = mat.emissive_factor();
        let emissive_factor = [ef[0] * em_strength, ef[1] * em_strength, ef[2] * em_strength];
        let emissive_tex = mat
            .emissive_texture()
            .and_then(|info| resolve_tex(info.texture().index()));
        let emissive_tf = mat
            .emissive_texture()
            .map(|info| extract_tex_tf(&info))
            .unwrap_or_default();

        let alpha_mode = match mat.alpha_mode() {
            gltf::material::AlphaMode::Opaque => AlphaMode3D::Opaque,
            gltf::material::AlphaMode::Mask => {
                AlphaMode3D::Mask(mat.alpha_cutoff().unwrap_or(0.5))
            }
            gltf::material::AlphaMode::Blend => AlphaMode3D::Blend,
        };

        materials.push(Material3D {
            name: mat
                .name()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("Material #{}", idx + 1)),
            base_color,
            diffuse_tex,
            base_color_tf,
            metallic,
            roughness,
            metallic_roughness_tex,
            mr_tf,
            normal_tex,
            normal_scale,
            normal_tf,
            occlusion_tex,
            occlusion_strength,
            occlusion_tf,
            emissive_factor,
            emissive_tex,
            emissive_tf,
            alpha_mode,
            double_sided: mat.double_sided(),
            unlit: mat.unlit(),
        });
    }

    // 4. Build node hierarchy (respecting active default scene so MultipleScenes works cleanly)
    let node_count = doc.nodes().count();
    let mut nodes: Vec<SceneNode3D> = Vec::with_capacity(node_count);
    for node in doc.nodes() {
        let tf = node.transform();
        let (t, r, s) = tf.clone().decomposed();
        let local_matrix = match tf {
            gltf::scene::Transform::Matrix { matrix } => Some(matrix),
            gltf::scene::Transform::Decomposed { .. } => None,
        };
        nodes.push(SceneNode3D {
            name: node
                .name()
                .map(|n| n.to_string())
                .unwrap_or_else(|| format!("Node {}", node.index())),
            parent: None,
            rest_t: t,
            rest_r: r,
            rest_s: s,
            local_matrix,
            is_joint: false,
        });
    }
    for node in doc.nodes() {
        let pid = node.index();
        for ch in node.children() {
            if let Some(cn) = nodes.get_mut(ch.index()) {
                cn.parent = Some(pid);
            }
        }
    }

    // Collect nodes belonging to the default scene (or all nodes if no scenes defined)
    let mut active_scene_nodes: HashSet<usize> = HashSet::new();
    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        let mut stack: Vec<gltf::Node<'_>> = scene.nodes().collect();
        while let Some(nd) = stack.pop() {
            if active_scene_nodes.insert(nd.index()) {
                for ch in nd.children() {
                    stack.push(ch);
                }
            }
        }
    }

    // 5. Build skins & mark joint nodes
    let mut skins = Vec::new();
    for skin in doc.skins() {
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        for &j in &joints {
            if let Some(n) = nodes.get_mut(j) {
                n.is_joint = true;
            }
        }
        let reader = skin.reader(|buf| buffers.get(buf.index()).map(|b| &b[..]));
        let mut ibms: Vec<[[f32; 4]; 4]> = reader
            .read_inverse_bind_matrices()
            .map(|iter| iter.collect())
            .unwrap_or_default();
        while ibms.len() < joints.len() {
            ibms.push(MAT4_ID);
        }
        skins.push(Skin3D {
            joints,
            inverse_bind_matrices: ibms,
        });
    }

    // 6. Extract meshes per node (supporting ALL 7 primitive modes + morph targets + TEXCOORD_0/1)
    let mut meshes = Vec::new();
    for node in doc.nodes() {
        if !active_scene_nodes.is_empty() && !active_scene_nodes.contains(&node.index()) {
            continue;
        }
        let Some(mesh) = node.mesh() else {
            continue;
        };
        let skin_idx = node.skin().map(|s| s.index());
        let mesh_name = mesh
            .name()
            .or_else(|| node.name())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("Mesh {}", mesh.index()));

        let default_weights: Vec<f32> = node
            .weights()
            .or_else(|| mesh.weights())
            .map(|w| w.to_vec())
            .unwrap_or_default();

        for (p_i, prim) in mesh.primitives().enumerate() {
            let reader = prim.reader(|buf| buffers.get(buf.index()).map(|b| &b[..]));
            let Some(pos_iter) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = pos_iter.collect();
            if positions.is_empty() {
                continue;
            }
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|it| it.collect())
                .unwrap_or_default();
            let has_authored_normals = normals.len() == positions.len();
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|tc| tc.into_f32().collect())
                .unwrap_or_default();
            let uvs1: Vec<[f32; 2]> = reader
                .read_tex_coords(1)
                .map(|tc| tc.into_f32().collect())
                .unwrap_or_default();
            let colors: Vec<[u8; 4]> = reader
                .read_colors(0)
                .map(|c| c.into_rgba_u8().collect())
                .unwrap_or_default();
            let raw_indices: Vec<u32> = reader
                .read_indices()
                .map(|idx| idx.into_u32().collect())
                .unwrap_or_else(|| (0..positions.len() as u32).collect());

            // Expand all 7 glTF primitive modes cleanly
            let (primitive_mode, indices) = match prim.mode() {
                gltf::mesh::Mode::Triangles => (PrimitiveMode3D::Triangles, raw_indices),
                gltf::mesh::Mode::TriangleStrip => {
                    let mut out = Vec::new();
                    if raw_indices.len() >= 3 {
                        for i in 0..raw_indices.len() - 2 {
                            if i % 2 == 0 {
                                out.push(raw_indices[i]);
                                out.push(raw_indices[i + 1]);
                                out.push(raw_indices[i + 2]);
                            } else {
                                out.push(raw_indices[i + 1]);
                                out.push(raw_indices[i]);
                                out.push(raw_indices[i + 2]);
                            }
                        }
                    }
                    (PrimitiveMode3D::Triangles, out)
                }
                gltf::mesh::Mode::TriangleFan => {
                    let mut out = Vec::new();
                    if raw_indices.len() >= 3 {
                        let root = raw_indices[0];
                        for i in 1..raw_indices.len() - 1 {
                            out.push(root);
                            out.push(raw_indices[i]);
                            out.push(raw_indices[i + 1]);
                        }
                    }
                    (PrimitiveMode3D::Triangles, out)
                }
                gltf::mesh::Mode::Lines => (PrimitiveMode3D::Lines, raw_indices),
                gltf::mesh::Mode::LineStrip => {
                    let mut out = Vec::new();
                    for w in raw_indices.windows(2) {
                        out.push(w[0]);
                        out.push(w[1]);
                    }
                    (PrimitiveMode3D::Lines, out)
                }
                gltf::mesh::Mode::LineLoop => {
                    let mut out = Vec::new();
                    for w in raw_indices.windows(2) {
                        out.push(w[0]);
                        out.push(w[1]);
                    }
                    if raw_indices.len() >= 2 {
                        out.push(*raw_indices.last().unwrap());
                        out.push(raw_indices[0]);
                    }
                    (PrimitiveMode3D::Lines, out)
                }
                gltf::mesh::Mode::Points => (PrimitiveMode3D::Points, raw_indices),
            };

            let skin_joints: Vec<[u16; 4]> = reader
                .read_joints(0)
                .map(|j| j.into_u16().collect())
                .unwrap_or_default();
            let skin_weights: Vec<[f32; 4]> = reader
                .read_weights(0)
                .map(|w| w.into_f32().collect())
                .unwrap_or_default();

            // Morph target delta positions
            let mut morph_targets: Vec<Vec<[f32; 3]>> = Vec::new();
            for (pos_deltas, _nrm_deltas, _tan_deltas) in reader.read_morph_targets() {
                if let Some(pd) = pos_deltas {
                    morph_targets.push(pd.collect());
                } else {
                    morph_targets.push(vec![[0.0, 0.0, 0.0]; positions.len()]);
                }
            }
            let mut morph_weights = default_weights.clone();
            while morph_weights.len() < morph_targets.len() {
                morph_weights.push(0.0);
            }

            meshes.push(SubMesh {
                name: if p_i == 0 {
                    mesh_name.clone()
                } else {
                    format!("{} [{}]", mesh_name, p_i)
                },
                primitive_mode,
                positions,
                normals,
                corner_normals: Vec::new(),
                has_authored_normals,
                uvs,
                uvs1,
                colors,
                indices,
                material_idx: prim.material().index(),
                node_idx: Some(node.index()),
                skin_idx,
                skin_joints,
                skin_weights,
                morph_frames: Vec::new(),
                morph_targets,
                morph_weights,
                surface_ids: Vec::new(),
            });
        }
    }

    // 7. Extract embedded animations (Step / Linear / CubicSpline + MorphTargetWeights)
    let mut animations = Vec::new();
    for (a_i, anim) in doc.animations().enumerate() {
        let mut channels = Vec::new();
        let mut duration = 0.0f32;
        for ch in anim.channels() {
            let node_idx = ch.target().node().index();
            let interp = match ch.sampler().interpolation() {
                gltf::animation::Interpolation::Step => AnimInterpolation3D::Step,
                gltf::animation::Interpolation::CubicSpline => AnimInterpolation3D::CubicSpline,
                gltf::animation::Interpolation::Linear => AnimInterpolation3D::Linear,
            };
            let reader = ch.reader(|buf| buffers.get(buf.index()).map(|b| &b[..]));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            if let Some(&last_t) = times.last() {
                duration = duration.max(last_t);
            }
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            let prop = match outputs {
                gltf::animation::util::ReadOutputs::Translations(it) => {
                    AnimProperty::Translation(it.collect())
                }
                gltf::animation::util::ReadOutputs::Rotations(rot) => {
                    AnimProperty::Rotation(rot.into_f32().collect())
                }
                gltf::animation::util::ReadOutputs::Scales(it) => {
                    AnimProperty::Scale(it.collect())
                }
                gltf::animation::util::ReadOutputs::MorphTargetWeights(w) => {
                    let vals: Vec<f32> = w.into_f32().collect();
                    let denom = if interp == AnimInterpolation3D::CubicSpline {
                        (times.len() * 3).max(1)
                    } else {
                        times.len().max(1)
                    };
                    let target_count = (vals.len() / denom).max(1);
                    AnimProperty::MorphWeights(vals, target_count)
                }
            };
            channels.push(AnimChannel3D {
                node_idx,
                times,
                interp,
                property: prop,
            });
        }
        if !channels.is_empty() {
            animations.push(AnimationClip3D {
                name: anim
                    .name()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("Animation {}", a_i + 1)),
                duration: duration.max(0.01),
                channels,
                morph_range: None,
            });
        }
    }

    let mut extra_notes = vec![
        ("FORMAT".into(), "glTF 2.0 (KHRONOS PBR)".into()),
        ("NODES".into(), nodes.len().to_string()),
    ];
    if !skins.is_empty() {
        extra_notes.push(("SKINS".into(), skins.len().to_string()));
    }
    let morph_mesh_count = meshes.iter().filter(|m| !m.morph_targets.is_empty()).count();
    if morph_mesh_count > 0 {
        extra_notes.push(("MORPH TARGETS".into(), morph_mesh_count.to_string()));
    }

    let decode_notice = if skipped_images > 0 {
        Some(format!(
            "glTF loaded ({} texture(s) used unsupported codec/missing URI; rendered with fallback PBR)",
            skipped_images
        ))
    } else if meshes.is_empty() {
        Some("glTF parsed with 0 mesh primitives (Draco/ext-only or empty scene)".into())
    } else {
        None
    };

    Ok(LoadedModel3D {
        kind,
        format_label: kind.short_badge().to_string(),
        meshes,
        materials,
        textures,
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes,
        skins,
        animations,
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes,
        decode_notice,
    })
}

// ============================================================================
// 2. Wavefront OBJ + MTL Decoder (with Nearby Texture Auto-Detection)
// ============================================================================

pub(crate) fn decode_obj(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let model_dir = path.parent().unwrap_or_else(|| Path::new("."));

    let mut raw_v: Vec<[f32; 3]> = Vec::new();
    let mut raw_vc: Vec<Option<[u8; 4]>> = Vec::new();
    let mut raw_vn: Vec<[f32; 3]> = Vec::new();
    let mut raw_vt: Vec<[f32; 2]> = Vec::new();

    let mut materials: Vec<Material3D> = Vec::new();
    let mut mat_map: HashMap<String, usize> = HashMap::new();
    let mut textures: Vec<Texture3D> = Vec::new();
    let mut loaded_tex_paths: HashMap<PathBuf, usize> = HashMap::new();

    // Pre-scan mtllib directives
    let mut mtl_files: Vec<PathBuf> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("mtllib ") {
            let candidate = model_dir.join(rest.trim());
            if candidate.is_file() {
                mtl_files.push(candidate);
            }
        }
    }
    // Also auto-detect <stem>.mtl if not explicitly found
    if mtl_files.is_empty() {
        let sibling_mtl = path.with_extension("mtl");
        if sibling_mtl.is_file() {
            mtl_files.push(sibling_mtl);
        }
    }
    for mtl_path in &mtl_files {
        if let Ok(mtl_txt) = std::fs::read_to_string(mtl_path) {
            parse_mtl_into(
                &mtl_txt,
                model_dir,
                nearby,
                &mut materials,
                &mut mat_map,
                &mut textures,
                &mut loaded_tex_paths,
            );
        }
    }

    struct GroupBuilder {
        name: String,
        mat_idx: Option<usize>,
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        colors: Vec<[u8; 4]>,
        indices: Vec<u32>,
        has_colors: bool,
    }
    let mut groups: Vec<GroupBuilder> = vec![GroupBuilder {
        name: "Default".into(),
        mat_idx: None,
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        colors: Vec::new(),
        indices: Vec::new(),
        has_colors: false,
    }];
    let mut cur_group = 0usize;

    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let mut parts = t.split_whitespace();
        let Some(tag) = parts.next() else {
            continue;
        };
        match tag {
            "v" => {
                let vals: Vec<f32> = parts.filter_map(|s| s.parse::<f32>().ok()).collect();
                if vals.len() >= 3 {
                    raw_v.push([vals[0], vals[1], vals[2]]);
                    if vals.len() >= 6 {
                        raw_vc.push(Some([
                            (vals[3].clamp(0.0, 1.0) * 255.0) as u8,
                            (vals[4].clamp(0.0, 1.0) * 255.0) as u8,
                            (vals[5].clamp(0.0, 1.0) * 255.0) as u8,
                            255,
                        ]));
                    } else {
                        raw_vc.push(None);
                    }
                }
            }
            "vn" => {
                let vals: Vec<f32> = parts.filter_map(|s| s.parse::<f32>().ok()).collect();
                if vals.len() >= 3 {
                    raw_vn.push([vals[0], vals[1], vals[2]]);
                }
            }
            "vt" => {
                let vals: Vec<f32> = parts.filter_map(|s| s.parse::<f32>().ok()).collect();
                if vals.len() >= 2 {
                    raw_vt.push([vals[0], 1.0 - vals[1]]);
                }
            }
            "usemtl" => {
                let mname = parts.collect::<Vec<_>>().join(" ");
                let mid = mat_map.get(&mname).copied();
                if groups[cur_group].indices.is_empty() {
                    groups[cur_group].mat_idx = mid;
                    if !mname.is_empty() {
                        groups[cur_group].name = mname;
                    }
                } else {
                    groups.push(GroupBuilder {
                        name: if mname.is_empty() {
                            format!("Group {}", groups.len())
                        } else {
                            mname
                        },
                        mat_idx: mid,
                        positions: Vec::new(),
                        normals: Vec::new(),
                        uvs: Vec::new(),
                        colors: Vec::new(),
                        indices: Vec::new(),
                        has_colors: false,
                    });
                    cur_group = groups.len() - 1;
                }
            }
            "f" => {
                let verts: Vec<(Option<usize>, Option<usize>, Option<usize>)> = parts
                    .map(|tok| {
                        let mut segs = tok.split('/');
                        let vi = segs
                            .next()
                            .and_then(|s| s.parse::<i32>().ok())
                            .and_then(|i| resolve_obj_idx(i, raw_v.len()));
                        let ti = segs
                            .next()
                            .and_then(|s| s.parse::<i32>().ok())
                            .and_then(|i| resolve_obj_idx(i, raw_vt.len()));
                        let ni = segs
                            .next()
                            .and_then(|s| s.parse::<i32>().ok())
                            .and_then(|i| resolve_obj_idx(i, raw_vn.len()));
                        (vi, ti, ni)
                    })
                    .filter(|(vi, _, _)| vi.is_some())
                    .collect();

                if verts.len() >= 3 {
                    let g = &mut groups[cur_group];
                    let base = g.positions.len() as u32;
                    for &(vi, ti, ni) in &verts {
                        let v_idx = vi.unwrap();
                        g.positions.push(raw_v[v_idx]);
                        if let Some(c) = raw_vc[v_idx] {
                            g.colors.push(c);
                            g.has_colors = true;
                        } else {
                            g.colors.push([220, 224, 232, 255]);
                        }
                        if let Some(t_idx) = ti {
                            g.uvs.push(raw_vt[t_idx]);
                        } else {
                            g.uvs.push([0.0, 0.0]);
                        }
                        if let Some(n_idx) = ni {
                            g.normals.push(raw_vn[n_idx]);
                        }
                    }
                    // Fan triangulation
                    for k in 1..(verts.len() - 1) {
                        g.indices.push(base);
                        g.indices.push(base + k as u32);
                        g.indices.push(base + k as u32 + 1);
                    }
                }
            }
            _ => {}
        }
    }

    let mut meshes: Vec<SubMesh> = groups
        .into_iter()
        .filter(|g| !g.positions.is_empty())
        .map(|g| SubMesh {
            name: g.name,
            positions: g.positions,
            normals: g.normals,
            uvs: if raw_vt.is_empty() { Vec::new() } else { g.uvs },
            colors: if g.has_colors { g.colors } else { Vec::new() },
            indices: g.indices,
            material_idx: g.mat_idx,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        })
        .collect();

    // Point-cloud OBJ fallback if vertices exist with no faces
    if meshes.is_empty() && !raw_v.is_empty() {
        let colors: Vec<[u8; 4]> = raw_vc
            .into_iter()
            .map(|c| c.unwrap_or([220, 224, 232, 255]))
            .collect();
        meshes.push(SubMesh {
            name: "OBJ Point Cloud".into(),
            positions: raw_v,
            normals: Vec::new(),
            uvs: Vec::new(),
            colors,
            indices: Vec::new(),
            material_idx: None,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        });
    }

    Ok(LoadedModel3D {
        kind: Model3DKind::Obj,
        format_label: String::new(),
        meshes,
        materials,
        textures,
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("MTL FILES".into(), mtl_files.len().to_string())],
        decode_notice: None,
    })
}

fn resolve_obj_idx(idx: i32, len: usize) -> Option<usize> {
    if idx > 0 {
        let u = (idx - 1) as usize;
        if u < len { Some(u) } else { None }
    } else if idx < 0 {
        let back = (-idx) as usize;
        len.checked_sub(back)
    } else {
        None
    }
}

fn parse_mtl_into(
    mtl_txt: &str,
    model_dir: &Path,
    nearby: &[PathBuf],
    materials: &mut Vec<Material3D>,
    mat_map: &mut HashMap<String, usize>,
    textures: &mut Vec<Texture3D>,
    loaded_tex_paths: &mut HashMap<PathBuf, usize>,
) {
    let mut cur_mat: Option<usize> = None;
    for line in mtl_txt.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let mut parts = t.split_whitespace();
        let Some(tag) = parts.next() else {
            continue;
        };
        match tag {
            "newmtl" => {
                let name = parts.collect::<Vec<_>>().join(" ");
                let idx = materials.len();
                materials.push(Material3D {
                    name: name.clone(),
                    base_color: [0.85, 0.86, 0.88, 1.0],
                    diffuse_tex: None,
                    ..Default::default()
                });
                mat_map.insert(name, idx);
                cur_mat = Some(idx);
            }
            "Kd" => {
                if let Some(mi) = cur_mat {
                    let vals: Vec<f32> = parts.filter_map(|s| s.parse().ok()).collect();
                    if vals.len() >= 3 {
                        materials[mi].base_color = [
                            vals[0].clamp(0.0, 1.0),
                            vals[1].clamp(0.0, 1.0),
                            vals[2].clamp(0.0, 1.0),
                            1.0,
                        ];
                    }
                }
            }
            "map_Kd" | "map_Ka" => {
                if let Some(mi) = cur_mat {
                    let rest = parts.collect::<Vec<_>>().join(" ");
                    if let Some(tex_path) = find_matching_texture(&rest, model_dir, nearby) {
                        let tid = if let Some(&existing) = loaded_tex_paths.get(&tex_path) {
                            Some(existing)
                        } else if let Ok(img) = image::open(&tex_path) {
                            let rgba = img.to_rgba8();
                            let (w, h) = rgba.dimensions();
                            let id = textures.len();
                            textures.push(Texture3D {
                                name: tex_path
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("tex")
                                    .to_string(),
                                width: w,
                                height: h,
                                rgba: rgba.into_raw(),
                                source: tex_path.to_string_lossy().to_string(),
                                wrap_s: WRAP_REPEAT,
            wrap_t: WRAP_REPEAT,
                            });
                            loaded_tex_paths.insert(tex_path, id);
                            Some(id)
                        } else {
                            None
                        };
                        if materials[mi].diffuse_tex.is_none() {
                            materials[mi].diffuse_tex = tid;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn decode_mtl_preview(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> LoadedModel3D {
    let text = String::from_utf8_lossy(bytes);
    let model_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut materials = Vec::new();
    let mut mat_map = HashMap::new();
    let mut textures = Vec::new();
    let mut loaded = HashMap::new();
    parse_mtl_into(
        &text,
        model_dir,
        nearby,
        &mut materials,
        &mut mat_map,
        &mut textures,
        &mut loaded,
    );
    // Generate a clean UV sphere preview mesh to showcase the material!
    let sphere = generate_uv_sphere(24, 16, if materials.is_empty() { None } else { Some(0) });
    LoadedModel3D {
        kind: Model3DKind::Mtl,
        format_label: String::new(),
        meshes: vec![sphere],
        materials,
        textures,
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [-1.0; 3],
        bounds_max: [1.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("PREVIEW".into(), "MATERIAL SPHERE".into())],
        decode_notice: Some("Showing material preview sphere for .MTL definition".into()),
    }
}

// ============================================================================
// 3. STL Decoder (Binary & ASCII)
// ============================================================================

pub(crate) fn decode_stl(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();

    // Detect binary vs ASCII STL
    let is_binary = if bytes.len() >= 84 {
        let tri_count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        let expected = 84usize.saturating_add(tri_count.saturating_mul(50));
        expected == bytes.len() || !bytes.starts_with(b"solid")
    } else {
        false
    };

    if is_binary && bytes.len() >= 84 {
        let tri_count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        let max_tris = ((bytes.len() - 84) / 50).min(tri_count);
        positions.reserve(max_tris * 3);
        normals.reserve(max_tris * 3);
        indices.reserve(max_tris * 3);
        for i in 0..max_tris {
            let o = 84 + i * 50;
            let n = [
                f32_le(bytes, o),
                f32_le(bytes, o + 4),
                f32_le(bytes, o + 8),
            ];
            let base = positions.len() as u32;
            for v in 0..3 {
                let vo = o + 12 + v * 12;
                positions.push([f32_le(bytes, vo), f32_le(bytes, vo + 4), f32_le(bytes, vo + 8)]);
                normals.push(n);
            }
            indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
    } else {
        let text = String::from_utf8_lossy(bytes);
        let mut cur_n = [0.0f32, 1.0, 0.0];
        let mut tri_verts = Vec::with_capacity(3);
        for line in text.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("facet normal") {
                let vals: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if vals.len() >= 3 {
                    cur_n = [vals[0], vals[1], vals[2]];
                }
            } else if let Some(rest) = t.strip_prefix("vertex") {
                let vals: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if vals.len() >= 3 {
                    tri_verts.push([vals[0], vals[1], vals[2]]);
                    if tri_verts.len() == 3 {
                        let base = positions.len() as u32;
                        for v in tri_verts.drain(..) {
                            positions.push(v);
                            normals.push(cur_n);
                        }
                        indices.extend_from_slice(&[base, base + 1, base + 2]);
                    }
                }
            }
        }
    }

    Ok(LoadedModel3D {
        kind: Model3DKind::Stl,
        format_label: String::new(),
        meshes: vec![SubMesh {
            name: "STL Mesh".into(),
            positions,
            normals,
            uvs: Vec::new(),
            colors: Vec::new(),
            indices,
            material_idx: None,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        }],
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("ENCODING".into(), if is_binary { "BINARY STL" } else { "ASCII STL" }.into())],
        decode_notice: None,
    })
}

// ============================================================================
// 4. PLY Mesh / Point Cloud / Full-Color 3D Gaussian Splat Decoder
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlyType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl PlyType {
    fn from_str(s: &str) -> Option<Self> {
        match s {
            "char" | "int8" => Some(Self::I8),
            "uchar" | "uint8" => Some(Self::U8),
            "short" | "int16" => Some(Self::I16),
            "ushort" | "uint16" => Some(Self::U16),
            "int" | "int32" => Some(Self::I32),
            "uint" | "uint32" => Some(Self::U32),
            "float" | "float32" => Some(Self::F32),
            "double" | "float64" => Some(Self::F64),
            _ => None,
        }
    }
    fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }
    fn read_f32(self, b: &[u8], off: usize, le: bool) -> f32 {
        match self {
            Self::I8 => b[off] as i8 as f32,
            Self::U8 => b[off] as f32,
            Self::I16 => {
                let arr = [b[off], b[off + 1]];
                (if le { i16::from_le_bytes(arr) } else { i16::from_be_bytes(arr) }) as f32
            }
            Self::U16 => {
                let arr = [b[off], b[off + 1]];
                (if le { u16::from_le_bytes(arr) } else { u16::from_be_bytes(arr) }) as f32
            }
            Self::I32 => {
                let arr = [b[off], b[off + 1], b[off + 2], b[off + 3]];
                (if le { i32::from_le_bytes(arr) } else { i32::from_be_bytes(arr) }) as f32
            }
            Self::U32 => {
                let arr = [b[off], b[off + 1], b[off + 2], b[off + 3]];
                (if le { u32::from_le_bytes(arr) } else { u32::from_be_bytes(arr) }) as f32
            }
            Self::F32 => {
                let arr = [b[off], b[off + 1], b[off + 2], b[off + 3]];
                if le { f32::from_le_bytes(arr) } else { f32::from_be_bytes(arr) }
            }
            Self::F64 => {
                let arr = [
                    b[off], b[off + 1], b[off + 2], b[off + 3], b[off + 4], b[off + 5], b[off + 6],
                    b[off + 7],
                ];
                (if le { f64::from_le_bytes(arr) } else { f64::from_be_bytes(arr) }) as f32
            }
        }
    }
}

fn decode_ply(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    // Locate end_header
    let header_end = bytes
        .windows(10)
        .position(|w| w == b"end_header")
        .ok_or_else(|| "Invalid PLY: missing end_header".to_string())?;
    let mut data_start = header_end + 10;
    while data_start < bytes.len() && (bytes[data_start] == b'\r' || bytes[data_start] == b'\n') {
        data_start += 1;
        if bytes[data_start - 1] == b'\n' {
            break;
        }
    }
    let header_str = String::from_utf8_lossy(&bytes[..header_end]);

    let mut is_ascii = true;
    let mut is_le = true;
    let mut vert_count = 0usize;
    let mut face_count = 0usize;
    let mut vert_props: Vec<(String, PlyType)> = Vec::new();
    let mut face_count_ty = PlyType::U8;
    let mut face_idx_ty = PlyType::I32;
    let mut section = "";

    for line in header_str.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "format" if parts.len() >= 2 => {
                is_ascii = parts[1] == "ascii";
                is_le = parts[1] != "binary_big_endian";
            }
            "element" if parts.len() >= 3 => {
                section = parts[1];
                let cnt = parts[2].parse::<usize>().unwrap_or(0);
                if section == "vertex" {
                    vert_count = cnt;
                } else if section == "face" {
                    face_count = cnt;
                }
            }
            "property" => {
                if section == "vertex" && parts.len() >= 3 && parts[1] != "list" {
                    if let Some(ty) = PlyType::from_str(parts[1]) {
                        vert_props.push((parts[2].to_string(), ty));
                    }
                } else if section == "face" && parts.len() >= 5 && parts[1] == "list" {
                    if let (Some(ct), Some(it)) = (PlyType::from_str(parts[2]), PlyType::from_str(parts[3])) {
                        face_count_ty = ct;
                        face_idx_ty = it;
                    }
                }
            }
            _ => {}
        }
    }

    let prop_idx = |name: &str| vert_props.iter().position(|(n, _)| n == name);
    let ix = prop_idx("x");
    let iy = prop_idx("y");
    let iz = prop_idx("z");
    let inx = prop_idx("nx");
    let iny = prop_idx("ny");
    let inz = prop_idx("nz");
    let ir = prop_idx("red").or_else(|| prop_idx("r"));
    let ig = prop_idx("green").or_else(|| prop_idx("g"));
    let ib = prop_idx("blue").or_else(|| prop_idx("b"));
    let idc0 = prop_idx("f_dc_0");
    let idc1 = prop_idx("f_dc_1");
    let idc2 = prop_idx("f_dc_2");
    let iop = prop_idx("opacity");
    let is0 = prop_idx("scale_0");
    let is1 = prop_idx("scale_1");
    let is2 = prop_idx("scale_2");
    let ir0 = prop_idx("rot_0");
    let ir1 = prop_idx("rot_1");
    let ir2 = prop_idx("rot_2");
    let ir3 = prop_idx("rot_3");

    let is_3dgs = idc0.is_some() && idc1.is_some() && idc2.is_some();

    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut colors = Vec::new();
    let mut indices = Vec::new();
    let mut splats = Vec::new();

    const SH_C0: f32 = 0.28209479177387814;

    // Cap giant splat files intelligently by striding so viewer stays responsive
    let max_splats = 350_000usize;
    let stride = if is_3dgs && vert_count > max_splats {
        (vert_count / max_splats).max(1)
    } else {
        1
    };

    if is_ascii {
        let body = String::from_utf8_lossy(&bytes[data_start..]);
        let mut lines = body.lines();
        for v_i in 0..vert_count {
            let Some(line) = lines.next() else { break };
            if v_i % stride != 0 {
                continue;
            }
            let vals: Vec<f32> = line
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            let get = |idx: Option<usize>| idx.and_then(|i| vals.get(i).copied()).unwrap_or(0.0);
            let pos = [get(ix), get(iy), get(iz)];
            if is_3dgs {
                let r = ((0.5 + SH_C0 * get(idc0)).clamp(0.0, 1.0) * 255.0) as u8;
                let g = ((0.5 + SH_C0 * get(idc1)).clamp(0.0, 1.0) * 255.0) as u8;
                let b = ((0.5 + SH_C0 * get(idc2)).clamp(0.0, 1.0) * 255.0) as u8;
                let alpha = iop.map_or(1.0, |i| 1.0 / (1.0 + (-vals.get(i).copied().unwrap_or(2.0)).exp()));
                let sc = [
                    is0.map_or(0.02, |i| vals.get(i).copied().unwrap_or(-4.0).exp().clamp(0.0005, 5.0)),
                    is1.map_or(0.02, |i| vals.get(i).copied().unwrap_or(-4.0).exp().clamp(0.0005, 5.0)),
                    is2.map_or(0.02, |i| vals.get(i).copied().unwrap_or(-4.0).exp().clamp(0.0005, 5.0)),
                ];
                let rot = normalize_quat([get(ir1), get(ir2), get(ir3), get(ir0)]);
                splats.push(GaussianSplat {
                    pos,
                    scale: sc,
                    rot,
                    color: [r, g, b],
                    alpha,
                });
            } else {
                positions.push(pos);
                if inx.is_some() && iny.is_some() && inz.is_some() {
                    normals.push([get(inx), get(iny), get(inz)]);
                }
                if ir.is_some() && ig.is_some() && ib.is_some() {
                    let (rv, gv, bv) = (get(ir), get(ig), get(ib));
                    let scale = if rv <= 1.0 && gv <= 1.0 && bv <= 1.0 { 255.0 } else { 1.0 };
                    colors.push([
                        (rv * scale).clamp(0.0, 255.0) as u8,
                        (gv * scale).clamp(0.0, 255.0) as u8,
                        (bv * scale).clamp(0.0, 255.0) as u8,
                        255,
                    ]);
                }
            }
        }
        if !is_3dgs {
            for _ in 0..face_count {
                let Some(line) = lines.next() else { break };
                let vals: Vec<u32> = line
                    .split_whitespace()
                    .filter_map(|s| s.parse::<u32>().ok())
                    .collect();
                if vals.len() >= 4 {
                    let n = (vals[0] as usize).min(vals.len() - 1);
                    for k in 1..n.saturating_sub(1) {
                        indices.push(vals[1]);
                        indices.push(vals[1 + k]);
                        indices.push(vals[2 + k]);
                    }
                }
            }
        }
    } else {
        // Binary PLY
        let mut offsets = Vec::with_capacity(vert_props.len());
        let mut row_bytes = 0usize;
        for (_, ty) in &vert_props {
            offsets.push(row_bytes);
            row_bytes += ty.size();
        }
        let mut cur = data_start;
        if is_3dgs {
            splats.reserve((vert_count / stride).min(max_splats));
        } else {
            positions.reserve(vert_count.min(500_000));
        }

        for v_i in 0..vert_count {
            if cur + row_bytes > bytes.len() {
                break;
            }
            if v_i % stride == 0 {
                let read = |idx: Option<usize>| -> f32 {
                    idx.map(|i| vert_props[i].1.read_f32(bytes, cur + offsets[i], is_le))
                        .unwrap_or(0.0)
                };
                let pos = [read(ix), read(iy), read(iz)];
                if is_3dgs {
                    let r = ((0.5 + SH_C0 * read(idc0)).clamp(0.0, 1.0) * 255.0) as u8;
                    let g = ((0.5 + SH_C0 * read(idc1)).clamp(0.0, 1.0) * 255.0) as u8;
                    let b = ((0.5 + SH_C0 * read(idc2)).clamp(0.0, 1.0) * 255.0) as u8;
                    let alpha = iop.map_or(1.0, |_| 1.0 / (1.0 + (-read(iop)).exp()));
                    let sc = [
                        is0.map_or(0.02, |_| read(is0).exp().clamp(0.0005, 5.0)),
                        is1.map_or(0.02, |_| read(is1).exp().clamp(0.0005, 5.0)),
                        is2.map_or(0.02, |_| read(is2).exp().clamp(0.0005, 5.0)),
                    ];
                    let rot = normalize_quat([read(ir1), read(ir2), read(ir3), read(ir0)]);
                    splats.push(GaussianSplat {
                        pos,
                        scale: sc,
                        rot,
                        color: [r, g, b],
                        alpha,
                    });
                } else {
                    positions.push(pos);
                    if inx.is_some() && iny.is_some() && inz.is_some() {
                        normals.push([read(inx), read(iny), read(inz)]);
                    }
                    if ir.is_some() && ig.is_some() && ib.is_some() {
                        let (rv, gv, bv) = (read(ir), read(ig), read(ib));
                        let scale = if matches!(vert_props[ir.unwrap()].1, PlyType::F32 | PlyType::F64)
                            && rv <= 1.0
                            && gv <= 1.0
                            && bv <= 1.0
                        {
                            255.0
                        } else {
                            1.0
                        };
                        colors.push([
                            (rv * scale).clamp(0.0, 255.0) as u8,
                            (gv * scale).clamp(0.0, 255.0) as u8,
                            (bv * scale).clamp(0.0, 255.0) as u8,
                            255,
                        ]);
                    }
                }
            }
            cur += row_bytes;
        }

        if !is_3dgs {
            let cs = face_count_ty.size();
            let is = face_idx_ty.size();
            for _ in 0..face_count {
                if cur + cs > bytes.len() {
                    break;
                }
                let cnt = face_count_ty.read_f32(bytes, cur, is_le) as usize;
                cur += cs;
                if cur + cnt * is > bytes.len() {
                    break;
                }
                let mut fv = Vec::with_capacity(cnt);
                for _ in 0..cnt {
                    fv.push(face_idx_ty.read_f32(bytes, cur, is_le) as u32);
                    cur += is;
                }
                for k in 1..cnt.saturating_sub(1) {
                    indices.push(fv[0]);
                    indices.push(fv[k]);
                    indices.push(fv[k + 1]);
                }
            }
        }
    }

    let meshes = if is_3dgs {
        Vec::new()
    } else {
        vec![SubMesh {
            name: "PLY Mesh".into(),
            positions,
            normals,
            uvs: Vec::new(),
            colors,
            indices,
            material_idx: None,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        }]
    };

    let mut extra_notes = vec![(
        "PLY MODE".into(),
        if is_3dgs {
            "3D GAUSSIAN SPLAT (SH-DC COLOR)".into()
        } else {
            "POLYGON MESH / POINT CLOUD".into()
        },
    )];
    if stride > 1 {
        extra_notes.push(("SPLAT STRIDE".into(), format!("1:{} ({} TOTAL)", stride, vert_count)));
    }

    Ok(LoadedModel3D {
        kind: Model3DKind::Ply,
        format_label: String::new(),
        meshes,
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats,
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes,
        decode_notice: None,
    })
}

// ============================================================================
// 5. Dedicated Gaussian Splat Decoders (.splat, .spz, .ksplat)
// ============================================================================

/// Standard antimatter15 `.splat` (32 bytes per splat: xyz f32*3, scale f32*3, rgba u8*4, rot u8*4).
fn decode_splat(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let total = bytes.len() / 32;
    if total == 0 {
        return Err("Empty .splat file".into());
    }
    let stride = (total / 350_000).max(1);
    let mut splats = Vec::with_capacity((total / stride).min(350_000));
    for i in (0..total).step_by(stride) {
        let o = i * 32;
        let pos = [f32_le(bytes, o), -f32_le(bytes, o + 4), -f32_le(bytes, o + 8)];
        let scale = [
            f32_le(bytes, o + 12).abs().clamp(0.0005, 5.0),
            f32_le(bytes, o + 16).abs().clamp(0.0005, 5.0),
            f32_le(bytes, o + 20).abs().clamp(0.0005, 5.0),
        ];
        let color = [bytes[o + 24], bytes[o + 25], bytes[o + 26]];
        let alpha = bytes[o + 27] as f32 / 255.0;
        let rot = normalize_quat([
            (bytes[o + 29] as f32 - 128.0) / 128.0,
            (bytes[o + 30] as f32 - 128.0) / 128.0,
            (bytes[o + 31] as f32 - 128.0) / 128.0,
            (bytes[o + 28] as f32 - 128.0) / 128.0,
        ]);
        splats.push(GaussianSplat {
            pos,
            scale,
            rot,
            color,
            alpha,
        });
    }
    Ok(LoadedModel3D {
        kind: Model3DKind::Splat,
        format_label: String::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats,
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("FORMAT".into(), "3D GAUSSIAN SPLAT (.SPLAT)".into())],
        decode_notice: None,
    })
}

/// Niantic `.spz` gzip-compressed Gaussian Splat decoder (v1/v2).
fn decode_spz(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let mut raw = Vec::new();
    let mut gz = GzDecoder::new(bytes);
    gz.read_to_end(&mut raw)
        .map_err(|e| format!("SPZ gzip decompress failed: {}", e))?;
    if raw.len() < 16 {
        return Err("SPZ payload too short".into());
    }
    let magic = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    if magic != 0x5053_474E {
        return Err("Invalid SPZ magic header".into());
    }
    let version = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    let num_points = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    let frac_bits = raw[13];

    let pos_bytes = if version == 1 { num_points * 6 } else { num_points * 9 };
    let alpha_off = 16 + pos_bytes;
    let color_off = alpha_off + num_points;
    let scale_off = color_off + num_points * 3;
    let rot_off = scale_off + num_points * 3;
    if color_off + num_points * 3 > raw.len() {
        return Err("Truncated SPZ splat arrays".into());
    }

    let stride = (num_points / 350_000).max(1);
    let mut splats = Vec::with_capacity((num_points / stride).min(350_000));
    let inv_scale = 1.0 / ((1u32 << frac_bits.min(20)) as f32);

    for i in (0..num_points).step_by(stride) {
        let pos = if version == 1 {
            let o = 16 + i * 6;
            [
                f16_to_f32(u16::from_le_bytes([raw[o], raw[o + 1]])),
                f16_to_f32(u16::from_le_bytes([raw[o + 2], raw[o + 3]])),
                f16_to_f32(u16::from_le_bytes([raw[o + 4], raw[o + 5]])),
            ]
        } else {
            let o = 16 + i * 9;
            [
                i24_le(&raw[o..o + 3]) as f32 * inv_scale,
                i24_le(&raw[o + 3..o + 6]) as f32 * inv_scale,
                i24_le(&raw[o + 6..o + 9]) as f32 * inv_scale,
            ]
        };
        let alpha = raw[alpha_off + i] as f32 / 255.0;
        let co = color_off + i * 3;
        let color = [raw[co], raw[co + 1], raw[co + 2]];
        let scale = if scale_off + i * 3 + 3 <= raw.len() {
            let so = scale_off + i * 3;
            [
                ((raw[so] as f32 / 16.0) - 10.0).exp().clamp(0.0005, 5.0),
                ((raw[so + 1] as f32 / 16.0) - 10.0).exp().clamp(0.0005, 5.0),
                ((raw[so + 2] as f32 / 16.0) - 10.0).exp().clamp(0.0005, 5.0),
            ]
        } else {
            [0.02, 0.02, 0.02]
        };
        let rot = if rot_off + i * 3 + 3 <= raw.len() {
            let ro = rot_off + i * 3;
            let x = raw[ro] as f32 / 127.5 - 1.0;
            let y = raw[ro + 1] as f32 / 127.5 - 1.0;
            let z = raw[ro + 2] as f32 / 127.5 - 1.0;
            let w = (1.0 - x * x - y * y - z * z).max(0.0).sqrt();
            normalize_quat([x, y, z, w])
        } else {
            [0.0, 0.0, 0.0, 1.0]
        };
        splats.push(GaussianSplat {
            pos,
            scale,
            rot,
            color,
            alpha,
        });
    }

    Ok(LoadedModel3D {
        kind: Model3DKind::Spz,
        format_label: String::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats,
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![
            ("SPZ VERSION".into(), format!("v{}", version)),
            ("TOTAL SPLATS".into(), num_points.to_string()),
        ],
        decode_notice: None,
    })
}

fn decode_ksplat(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    if bytes.len() < 4096 {
        return Err("KSPLAT file too small".into());
    }
    let major = bytes[0];
    let minor = bytes[1];
    let splat_count = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
    let compression = u16::from_le_bytes([bytes[20], bytes[21]]);
    let mut splats = Vec::new();
    // Uncompressed level-0 ksplat sections start after 4096-byte header + 1024-byte section header
    if compression == 0 && bytes.len() > 5120 {
        let data = &bytes[5120..];
        let stride_bytes = 44usize;
        let count = (data.len() / stride_bytes).min(splat_count);
        let step = (count / 350_000).max(1);
        for i in (0..count).step_by(step) {
            let o = i * stride_bytes;
            let pos = [f32_le(data, o), f32_le(data, o + 4), f32_le(data, o + 8)];
            let scale = [
                f32_le(data, o + 12).abs().clamp(0.0005, 5.0),
                f32_le(data, o + 16).abs().clamp(0.0005, 5.0),
                f32_le(data, o + 20).abs().clamp(0.0005, 5.0),
            ];
            let rot = normalize_quat([
                f32_le(data, o + 28),
                f32_le(data, o + 32),
                f32_le(data, o + 36),
                f32_le(data, o + 24),
            ]);
            let color = [data[o + 40], data[o + 41], data[o + 42]];
            let alpha = data[o + 43] as f32 / 255.0;
            splats.push(GaussianSplat {
                pos,
                scale,
                rot,
                color,
                alpha,
            });
        }
    }
    let notice = if splats.is_empty() {
        Some(format!(
            "KSPLAT v{}.{} (compression level {}, {} splats) — quantized block layout inspected",
            major, minor, compression, splat_count
        ))
    } else {
        None
    };
    Ok(LoadedModel3D {
        kind: Model3DKind::Ksplat,
        format_label: String::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats,
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![
            ("KSPLAT VERSION".into(), format!("v{}.{}", major, minor)),
            ("COMPRESSION".into(), format!("LEVEL {}", compression)),
            ("SPLAT COUNT".into(), splat_count.to_string()),
        ],
        decode_notice: notice,
    })
}

// ============================================================================
// 6. Autodesk FBX Decoder (TextureCraft / craft-mesh style: Binary v7100-7700 + ASCII)
//    - Full FbxNode tree (Binary 32/64-bit + zlib arrays + recursive ASCII FBX)
//    - Objects UID table + Connections (OO / OP) graph & instanced geometries
//    - Shared MappingInformationType x ReferenceInformationType attribute pullers
//      (ByPolygonVertex, ByVertice/ByVertex, ByPolygon, AllSame x Direct/IndexToDirect)
//    - Normals, UVs, Vertex Colors, per-polygon Material slot splitting
//    - Full FBX node TRS + Pre/PostRotation + Pivot + Geometric* + Z-up GlobalSettings
//    - Embedded Video Content textures + disk texture fallback
// ============================================================================

const MAX_FBX_ARRAY_BYTES: usize = 256 * 1024 * 1024;
const MAX_FBX_DEPTH: usize = 64;

enum FbxProp {
    Bool(bool),
    I16(i16),
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    Str(String),
    Bytes(Vec<u8>),
    F64Arr(Vec<f64>),
    I32Arr(Vec<i32>),
    I64Arr(Vec<i64>),
}

impl FbxProp {
    fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::I64(v) => Some(v),
            Self::I32(v) => Some(v as i64),
            Self::I16(v) => Some(v as i64),
            Self::F64(v) if v.is_finite() => Some(v as i64),
            Self::F32(v) if v.is_finite() => Some(v as i64),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::F64(v) if v.is_finite() => Some(v),
            Self::F32(v) if v.is_finite() => Some(v as f64),
            Self::I64(v) => Some(v as f64),
            Self::I32(v) => Some(v as f64),
            Self::I16(v) => Some(v as f64),
            Self::Bool(b) => Some(if b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

struct FbxNode {
    name: String,
    props: Vec<FbxProp>,
    children: Vec<FbxNode>,
}

impl FbxNode {
    fn child(&self, name: &str) -> Option<&FbxNode> {
        self.children.iter().find(|c| c.name == name)
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a FbxNode> {
        self.children.iter().filter(move |c| c.name == name)
    }

    fn first_str(&self) -> Option<&str> {
        self.props.first().and_then(FbxProp::as_str)
    }

    fn first_i64_arr(&self) -> Option<&[i32]> {
        match self.props.first()? {
            FbxProp::I32Arr(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    fn first_f64_arr(&self) -> Option<&[f64]> {
        match self.props.first()? {
            FbxProp::F64Arr(v) => Some(v.as_slice()),
            _ => None,
        }
    }
}

fn fbx_clean_name(raw: &str) -> String {
    raw.split('\0')
        .next()
        .unwrap_or(raw)
        .split("::")
        .last()
        .unwrap_or(raw)
        .trim()
        .to_string()
}

fn fbx_euler_mat4(deg: [f64; 3], order: i32) -> [[f32; 4]; 4] {
    let rx = (deg[0] as f32).to_radians();
    let ry = (deg[1] as f32).to_radians();
    let rz = (deg[2] as f32).to_radians();
    let (sx, cx) = rx.sin_cos();
    let (sy, cy) = ry.sin_cos();
    let (sz, cz) = rz.sin_cos();
    let mx = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, cx, sx, 0.0],
        [0.0, -sx, cx, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let my = [
        [cy, 0.0, -sy, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [sy, 0.0, cy, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mz = [
        [cz, sz, 0.0, 0.0],
        [-sz, cz, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    // FBX RotationOrder: 0=XYZ(Rz*Ry*Rx), 1=XZY(Ry*Rz*Rx), 2=YZX(Rx*Rz*Ry),
    // 3=YXZ(Rz*Rx*Ry), 4=ZXY(Ry*Rx*Rz), 5=ZYX(Rx*Ry*Rz).
    match order {
        1 => mat4_mul(my, mat4_mul(mz, mx)),
        2 => mat4_mul(mx, mat4_mul(mz, my)),
        3 => mat4_mul(mz, mat4_mul(mx, my)),
        4 => mat4_mul(my, mat4_mul(mx, mz)),
        5 => mat4_mul(mx, mat4_mul(my, mz)),
        _ => mat4_mul(mz, mat4_mul(my, mx)),
    }
}

fn fbx_translate_mat4(t: [f64; 3]) -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0] as f32, t[1] as f32, t[2] as f32, 1.0],
    ]
}

fn fbx_scale_mat4(s: [f64; 3]) -> [[f32; 4]; 4] {
    [
        [s[0] as f32, 0.0, 0.0, 0.0],
        [0.0, s[1] as f32, 0.0, 0.0],
        [0.0, 0.0, s[2] as f32, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn fbx_props_map(node: &FbxNode) -> HashMap<String, Vec<f64>> {
    let mut map = HashMap::new();
    for pnode in node
        .children
        .iter()
        .filter(|c| c.name == "Properties70" || c.name == "Properties60")
    {
        for p in pnode.children_named("P") {
            let Some(key) = p.first_str() else { continue };
            // Properties70: (name, type, label, flags, val...)
            let start = if pnode.name == "Properties70" { 4 } else { 3 };
            if start < p.props.len() {
                let vals: Vec<f64> = p.props[start..]
                    .iter()
                    .filter_map(FbxProp::as_f64)
                    .collect();
                if !vals.is_empty() {
                    map.insert(key.to_string(), vals);
                }
            }
        }
    }
    map
}

fn fbx_vec3_prop(props: &HashMap<String, Vec<f64>>, key: &str, default: [f64; 3]) -> [f64; 3] {
    match props.get(key) {
        Some(v) if v.len() >= 3 => [v[0], v[1], v[2]],
        _ => default,
    }
}

fn fbx_scalar_prop(props: &HashMap<String, Vec<f64>>, key: &str) -> Option<f64> {
    props.get(key).and_then(|v| v.first().copied())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FbxMapping {
    ByPolygonVertex,
    ByVertex,
    ByPolygon,
    AllSame,
    Unsupported,
}

fn parse_fbx_mapping(layer: &FbxNode) -> FbxMapping {
    let s = layer
        .child("MappingInformationType")
        .and_then(FbxNode::first_str)
        .unwrap_or("ByPolygonVertex");
    match s {
        "ByPolygonVertex" => FbxMapping::ByPolygonVertex,
        "ByVertice" | "ByVertex" => FbxMapping::ByVertex,
        "ByPolygon" => FbxMapping::ByPolygon,
        "AllSame" => FbxMapping::AllSame,
        "ByEdge" => FbxMapping::Unsupported,
        _ => FbxMapping::ByPolygonVertex,
    }
}

fn parse_fbx_is_indexed(layer: &FbxNode) -> bool {
    layer
        .child("ReferenceInformationType")
        .and_then(FbxNode::first_str)
        .map(|s| s == "IndexToDirect" || s == "Index")
        .unwrap_or(false)
}

/// TextureCraft / craft-mesh style attribute puller: resolves MappingInformationType x ReferenceInformationType
/// into a per-corner value (`stride` f64 elements per entry). Missing index arrays safely fall back to identity.
fn fbx_pull_attr_f64<'a>(
    values: &'a [f64],
    indices: Option<&[i32]>,
    mapping: FbxMapping,
    is_indexed: bool,
    stride: usize,
    pv_i: usize,
    vert_i: usize,
    poly_i: usize,
) -> Option<&'a [f64]> {
    if values.len() < stride || mapping == FbxMapping::Unsupported {
        return None;
    }
    let raw_idx = match mapping {
        FbxMapping::ByPolygonVertex => pv_i,
        FbxMapping::ByVertex => vert_i,
        FbxMapping::ByPolygon => poly_i,
        FbxMapping::AllSame => 0,
        FbxMapping::Unsupported => return None,
    };
    let resolved = if is_indexed {
        match indices {
            Some(idxs) if !idxs.is_empty() => {
                let id = *idxs.get(raw_idx)?;
                if id < 0 {
                    return None;
                }
                id as usize
            }
            _ => raw_idx,
        }
    } else {
        raw_idx
    };
    let off = resolved.checked_mul(stride)?;
    values.get(off..off + stride)
}

fn fbx_pull_mat_slot(
    mat_ids: &[i32],
    mapping: FbxMapping,
    poly_i: usize,
) -> usize {
    if mat_ids.is_empty() {
        return 0;
    }
    let id = match mapping {
        FbxMapping::AllSame => mat_ids[0],
        FbxMapping::ByPolygon => mat_ids.get(poly_i).copied().unwrap_or(mat_ids[0]),
        _ => mat_ids[0],
    };
    id.max(0) as usize
}

struct FbxGeomData {
    name: String,
    verts: Vec<f64>,
    poly_idx: Vec<i32>,
    normals: Vec<f64>,
    normal_idx: Option<Vec<i32>>,
    normal_map: FbxMapping,
    normal_indexed: bool,
    uvs: Vec<f64>,
    uv_idx: Option<Vec<i32>>,
    uv_map: FbxMapping,
    uv_indexed: bool,
    colors: Vec<f64>,
    color_idx: Option<Vec<i32>>,
    color_map: FbxMapping,
    color_indexed: bool,
    mat_ids: Vec<i32>,
    mat_map: FbxMapping,
}

struct FbxModelData {
    name: String,
    geom_mat: [[f32; 4]; 4],
    has_geom_mat: bool,
    scene_node_idx: usize,
}

struct FbxTexData {
    path_refs: Vec<String>,
    video_uid: Option<i64>,
}

struct FbxVideoData {
    path_refs: Vec<String>,
    content: Option<Vec<u8>>,
    name: String,
}

fn parse_fbx_geometry(node: &FbxNode) -> Option<FbxGeomData> {
    let verts = node.child("Vertices")?.first_f64_arr()?.to_vec();
    let poly_idx = node.child("PolygonVertexIndex")?.first_i64_arr()?.to_vec();
    if verts.len() < 9 || poly_idx.is_empty() {
        return None;
    }
    let name = node
        .props
        .get(1)
        .and_then(FbxProp::as_str)
        .or_else(|| node.first_str())
        .map(fbx_clean_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "FBX Mesh".into());

    let mut normals = Vec::new();
    let mut normal_idx = None;
    let mut normal_map = FbxMapping::Unsupported;
    let mut normal_indexed = false;
    if let Some(ln) = node.child("LayerElementNormal") {
        if let Some(arr) = ln.child("Normals").and_then(FbxNode::first_f64_arr) {
            normals = arr.to_vec();
            normal_idx = ln.child("NormalsIndex").and_then(FbxNode::first_i64_arr).map(|a| a.to_vec());
            normal_map = parse_fbx_mapping(ln);
            normal_indexed = parse_fbx_is_indexed(ln);
        }
    }

    let mut uvs = Vec::new();
    let mut uv_idx = None;
    let mut uv_map = FbxMapping::Unsupported;
    let mut uv_indexed = false;
    if let Some(lu) = node.child("LayerElementUV") {
        if let Some(arr) = lu.child("UV").and_then(FbxNode::first_f64_arr) {
            uvs = arr.to_vec();
            uv_idx = lu.child("UVIndex").and_then(FbxNode::first_i64_arr).map(|a| a.to_vec());
            uv_map = parse_fbx_mapping(lu);
            uv_indexed = parse_fbx_is_indexed(lu);
        }
    }

    let mut colors = Vec::new();
    let mut color_idx = None;
    let mut color_map = FbxMapping::Unsupported;
    let mut color_indexed = false;
    if let Some(lc) = node.child("LayerElementColor") {
        if let Some(arr) = lc.child("Colors").and_then(FbxNode::first_f64_arr) {
            colors = arr.to_vec();
            color_idx = lc.child("ColorIndex").and_then(FbxNode::first_i64_arr).map(|a| a.to_vec());
            color_map = parse_fbx_mapping(lc);
            color_indexed = parse_fbx_is_indexed(lc);
        }
    }

    let mut mat_ids = Vec::new();
    let mut mat_map = FbxMapping::AllSame;
    if let Some(lm) = node.child("LayerElementMaterial") {
        if let Some(arr) = lm.child("Materials").and_then(FbxNode::first_i64_arr) {
            mat_ids = arr.to_vec();
            mat_map = parse_fbx_mapping(lm);
        }
    }

    Some(FbxGeomData {
        name,
        verts,
        poly_idx,
        normals,
        normal_idx,
        normal_map,
        normal_indexed,
        uvs,
        uv_idx,
        uv_map,
        uv_indexed,
        colors,
        color_idx,
        color_map,
        color_indexed,
        mat_ids,
        mat_map,
    })
}

fn build_fbx_submeshes(
    geom: &FbxGeomData,
    model_name: &str,
    model_mats: &[usize],
    node_idx: Option<usize>,
    geom_mat: Option<[[f32; 4]; 4]>,
) -> Vec<SubMesh> {
    let raw_v: Vec<[f32; 3]> = geom
        .verts
        .chunks_exact(3)
        .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
        .collect();
    if raw_v.is_empty() {
        return Vec::new();
    }

    let nrm_mat = geom_mat.and_then(|gm| mat3_inverse_transpose(gm));

    // Bucket triangulated corners by FBX material slot index so each slot gets its own SubMesh.
    struct Bucket {
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        colors: Vec<[u8; 4]>,
        indices: Vec<u32>,
    }
    let mut buckets: HashMap<usize, Bucket> = HashMap::new();
    let has_normals = !geom.normals.is_empty() && geom.normal_map != FbxMapping::Unsupported;
    let has_uvs = !geom.uvs.is_empty() && geom.uv_map != FbxMapping::Unsupported;
    let has_colors = !geom.colors.is_empty() && geom.color_map != FbxMapping::Unsupported;

    let mut poly: Vec<(usize, usize)> = Vec::new();
    let mut poly_i = 0usize;

    for (pv_i, &raw_i) in geom.poly_idx.iter().enumerate() {
        let end_poly = raw_i < 0;
        let vi = if end_poly { (!raw_i) as usize } else { raw_i as usize };
        if vi < raw_v.len() {
            poly.push((vi, pv_i));
        }
        if end_poly {
            if poly.len() >= 3 {
                let slot = fbx_pull_mat_slot(&geom.mat_ids, geom.mat_map, poly_i);
                let bucket = buckets.entry(slot).or_insert_with(|| Bucket {
                    positions: Vec::new(),
                    normals: Vec::new(),
                    uvs: Vec::new(),
                    colors: Vec::new(),
                    indices: Vec::new(),
                });
                let base = bucket.positions.len() as u32;
                for &(v, corner_pv) in &poly {
                    let mut p = raw_v[v];
                    if let Some(gm) = geom_mat {
                        p = mat4_mul_point(&gm, p);
                    }
                    bucket.positions.push(p);

                    if has_normals {
                        let mut n = if let Some(ns) = fbx_pull_attr_f64(
                            &geom.normals,
                            geom.normal_idx.as_deref(),
                            geom.normal_map,
                            geom.normal_indexed,
                            3,
                            corner_pv,
                            v,
                            poly_i,
                        ) {
                            [ns[0] as f32, ns[1] as f32, ns[2] as f32]
                        } else {
                            [0.0, 1.0, 0.0]
                        };
                        if let Some(nm) = nrm_mat {
                            n = mat3_mul_vec(&nm, n);
                        }
                        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                        if l > 1e-6 && l.is_finite() {
                            n = [n[0] / l, n[1] / l, n[2] / l];
                        } else {
                            n = [0.0, 1.0, 0.0];
                        }
                        bucket.normals.push(n);
                    }

                    if has_uvs {
                        let uv = if let Some(us) = fbx_pull_attr_f64(
                            &geom.uvs,
                            geom.uv_idx.as_deref(),
                            geom.uv_map,
                            geom.uv_indexed,
                            2,
                            corner_pv,
                            v,
                            poly_i,
                        ) {
                            [us[0] as f32, 1.0 - us[1] as f32]
                        } else {
                            [0.0, 0.0]
                        };
                        bucket.uvs.push(uv);
                    }

                    if has_colors {
                        let c = if let Some(cs) = fbx_pull_attr_f64(
                            &geom.colors,
                            geom.color_idx.as_deref(),
                            geom.color_map,
                            geom.color_indexed,
                            4,
                            corner_pv,
                            v,
                            poly_i,
                        ) {
                            [
                                (cs[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (cs[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (cs[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                                (cs[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                            ]
                        } else {
                            [255, 255, 255, 255]
                        };
                        bucket.colors.push(c);
                    }
                }
                for k in 1..(poly.len() - 1) {
                    bucket.indices.push(base);
                    bucket.indices.push(base + k as u32);
                    bucket.indices.push(base + k as u32 + 1);
                }
            }
            poly.clear();
            poly_i += 1;
        }
    }

    let mut slot_keys: Vec<usize> = buckets.keys().copied().collect();
    slot_keys.sort_unstable();
    let multi_slot = slot_keys.len() > 1;
    let mut out = Vec::with_capacity(slot_keys.len());

    for slot in slot_keys {
        let Some(b) = buckets.remove(&slot) else { continue };
        if b.positions.is_empty() {
            continue;
        }
        let mat_idx = model_mats
            .get(slot)
            .copied()
            .or_else(|| model_mats.first().copied());
        let name = if multi_slot {
            format!("{} [mat {}]", model_name, slot)
        } else {
            model_name.to_string()
        };
        let has_auth_n = b.normals.len() == b.positions.len() && !b.normals.is_empty();
        out.push(SubMesh {
            name,
            positions: b.positions,
            normals: if has_auth_n { b.normals } else { Vec::new() },
            has_authored_normals: has_auth_n,
            uvs: b.uvs,
            colors: b.colors,
            indices: b.indices,
            material_idx: mat_idx,
            node_idx,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        });
    }
    out
}

fn mat3_inverse_transpose(m: [[f32; 4]; 4]) -> Option<[[f32; 3]; 3]> {
    let a = m[0][0]; let b = m[1][0]; let c = m[2][0];
    let d = m[0][1]; let e = m[1][1]; let f = m[2][1];
    let g = m[0][2]; let h = m[1][2]; let i = m[2][2];
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if det.abs() < 1e-10 || !det.is_finite() {
        return None;
    }
    let id = 1.0 / det;
    // Row-major cofactor matrix / det == (M^-1)^T.
    Some([
        [(e * i - f * h) * id, (f * g - d * i) * id, (d * h - e * g) * id],
        [(c * h - b * i) * id, (a * i - c * g) * id, (b * g - a * h) * id],
        [(b * f - c * e) * id, (c * d - a * f) * id, (a * e - b * d) * id],
    ])
}

fn mat3_mul_vec(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn decode_fbx(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    let (root_nodes, version_label) = if bytes.starts_with(b"Kaydara FBX Binary") && bytes.len() >= 27 {
        let version = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
        let is_64 = version >= 7500;
        let mut cur = 27usize;
        let tree = parse_fbx_bin_nodes(bytes, &mut cur, bytes.len(), is_64, 0);
        (tree, format!("BINARY FBX v{}", version))
    } else {
        let text = String::from_utf8_lossy(bytes);
        let tree = parse_fbx_ascii_doc(&text);
        (tree, "ASCII FBX".to_string())
    };

    // GlobalSettings: detect Z-up (Blender / 3dsMax) so models stand upright automatically.
    let mut z_up_root: Option<usize> = None;
    let mut nodes: Vec<SceneNode3D> = Vec::new();
    let mut anim_names: Vec<String> = Vec::new();
    if let Some(gs) = root_nodes.iter().find(|n| n.name == "GlobalSettings") {
        let gprops = fbx_props_map(gs);
        let up_axis = fbx_scalar_prop(&gprops, "UpAxis").map(|v| v.round() as i32).unwrap_or(1);
        let up_sign = fbx_scalar_prop(&gprops, "UpAxisSign").map(|v| v.round() as i32).unwrap_or(1);
        if up_axis == 2 {
            let deg = if up_sign < 0 { 90.0 } else { -90.0 };
            z_up_root = Some(nodes.len());
            nodes.push(SceneNode3D {
                name: "FBX Z-Up Root".into(),
                parent: None,
                rest_t: [0.0; 3],
                rest_r: [0.0, 0.0, 0.0, 1.0],
                rest_s: [1.0; 3],
                local_matrix: Some(fbx_euler_mat4([deg, 0.0, 0.0], 0)),
                is_joint: false,
            });
        }
    }

    let mut geometries: HashMap<i64, FbxGeomData> = HashMap::new();
    let mut geom_order: Vec<i64> = Vec::new();
    let mut models: HashMap<i64, FbxModelData> = HashMap::new();
    let mut model_order: Vec<i64> = Vec::new();
    let mut fbx_materials: HashMap<i64, Material3D> = HashMap::new();
    let mut mat_uid_to_idx: HashMap<i64, usize> = HashMap::new();
    let mut materials: Vec<Material3D> = Vec::new();
    let mut fbx_textures: HashMap<i64, FbxTexData> = HashMap::new();
    let mut fbx_videos: HashMap<i64, FbxVideoData> = HashMap::new();

    if let Some(objects) = root_nodes.iter().find(|n| n.name == "Objects") {
        for obj in &objects.children {
            let uid = obj.props.first().and_then(FbxProp::as_i64).unwrap_or(0);
            match obj.name.as_str() {
                "Geometry" => {
                    if let Some(g) = parse_fbx_geometry(obj) {
                        geometries.insert(uid, g);
                        geom_order.push(uid);
                    }
                }
                "Model" => {
                    let raw_name = obj.props.get(1).and_then(FbxProp::as_str).unwrap_or("Node");
                    let subclass = obj
                        .props
                        .get(2)
                        .and_then(FbxProp::as_str)
                        .unwrap_or("Null")
                        .to_string();
                    let props = fbx_props_map(obj);
                    let t = fbx_vec3_prop(&props, "Lcl Translation", [0.0; 3]);
                    let r = fbx_vec3_prop(&props, "Lcl Rotation", [0.0; 3]);
                    let s = fbx_vec3_prop(&props, "Lcl Scaling", [1.0; 3]);
                    let pre_r = fbx_vec3_prop(&props, "PreRotation", [0.0; 3]);
                    let post_r = fbx_vec3_prop(&props, "PostRotation", [0.0; 3]);
                    let r_order = fbx_scalar_prop(&props, "RotationOrder").map(|v| v.round() as i32).unwrap_or(0);
                    let r_off = fbx_vec3_prop(&props, "RotationOffset", [0.0; 3]);
                    let r_piv = fbx_vec3_prop(&props, "RotationPivot", [0.0; 3]);
                    let s_off = fbx_vec3_prop(&props, "ScalingOffset", [0.0; 3]);
                    let s_piv = fbx_vec3_prop(&props, "ScalingPivot", [0.0; 3]);
                    let gt = fbx_vec3_prop(&props, "GeometricTranslation", [0.0; 3]);
                    let gr = fbx_vec3_prop(&props, "GeometricRotation", [0.0; 3]);
                    let gs = fbx_vec3_prop(&props, "GeometricScaling", [1.0; 3]);

                    let local_mat = mat4_mul(
                        fbx_translate_mat4(t),
                        mat4_mul(
                            fbx_translate_mat4(r_off),
                            mat4_mul(
                                fbx_translate_mat4(r_piv),
                                mat4_mul(
                                    fbx_euler_mat4(pre_r, 0),
                                    mat4_mul(
                                        fbx_euler_mat4(r, r_order),
                                        mat4_mul(
                                            fbx_euler_mat4(post_r, 0),
                                            mat4_mul(
                                                fbx_translate_mat4([-r_piv[0], -r_piv[1], -r_piv[2]]),
                                                mat4_mul(
                                                    fbx_translate_mat4(s_off),
                                                    mat4_mul(
                                                        fbx_translate_mat4(s_piv),
                                                        mat4_mul(
                                                            fbx_scale_mat4(s),
                                                            fbx_translate_mat4([-s_piv[0], -s_piv[1], -s_piv[2]]),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    );
                    let has_geom_mat = gt.iter().any(|&v| v.abs() > 1e-6)
                        || gr.iter().any(|&v| v.abs() > 1e-6)
                        || gs.iter().any(|&v| (v - 1.0).abs() > 1e-6);
                    let geom_mat = mat4_mul(
                        fbx_translate_mat4(gt),
                        mat4_mul(fbx_euler_mat4(gr, 0), fbx_scale_mat4(gs)),
                    );

                    let clean = fbx_clean_name(raw_name);
                    let is_joint = subclass.contains("LimbNode") || subclass.contains("Bone");
                    let sni = nodes.len();
                    nodes.push(SceneNode3D {
                        name: if clean.is_empty() { "FBX Node".into() } else { clean.clone() },
                        parent: z_up_root,
                        rest_t: [0.0; 3],
                        rest_r: [0.0, 0.0, 0.0, 1.0],
                        rest_s: [1.0; 3],
                        local_matrix: Some(local_mat),
                        is_joint,
                    });
                    models.insert(
                        uid,
                        FbxModelData {
                            name: if clean.is_empty() { "FBX Mesh".into() } else { clean },
                            geom_mat,
                            has_geom_mat,
                            scene_node_idx: sni,
                        },
                    );
                    model_order.push(uid);
                }
                "Material" => {
                    let mname = obj
                        .props
                        .get(1)
                        .and_then(FbxProp::as_str)
                        .map(fbx_clean_name)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("FBX Material {}", materials.len() + 1));
                    let props = fbx_props_map(obj);
                    let dc = props
                        .get("Maya|baseColor")
                        .or_else(|| props.get("BaseColor"))
                        .or_else(|| props.get("DiffuseColor"))
                        .or_else(|| props.get("Diffuse"))
                        .filter(|v| v.len() >= 3)
                        .map(|v| [v[0] as f32, v[1] as f32, v[2] as f32])
                        .unwrap_or([0.82, 0.84, 0.88]);
                    let df = fbx_scalar_prop(&props, "DiffuseFactor").unwrap_or(1.0) as f32;
                    let ec = fbx_vec3_prop(&props, "EmissiveColor", [0.0; 3]);
                    let ef = fbx_scalar_prop(&props, "EmissiveFactor").unwrap_or(0.0) as f32;
                    let op = fbx_scalar_prop(&props, "Opacity")
                        .map(|v| v as f32)
                        .or_else(|| fbx_scalar_prop(&props, "TransparencyFactor").map(|t| (1.0 - t) as f32))
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0);
                    let rough = fbx_scalar_prop(&props, "Maya|roughness")
                        .or_else(|| fbx_scalar_prop(&props, "Roughness"))
                        .map(|v| v as f32)
                        .or_else(|| {
                            fbx_scalar_prop(&props, "ShininessExponent")
                                .or_else(|| fbx_scalar_prop(&props, "Shininess"))
                                .map(|s| (1.0 - (s as f32 / 100.0).clamp(0.0, 1.0)).clamp(0.08, 0.96))
                        })
                        .unwrap_or(0.6)
                        .clamp(0.04, 1.0);
                    let metal = fbx_scalar_prop(&props, "Maya|metalness")
                        .or_else(|| fbx_scalar_prop(&props, "Metallic"))
                        .or_else(|| fbx_scalar_prop(&props, "Metalness"))
                        .map(|v| v as f32)
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    fbx_materials.insert(
                        uid,
                        Material3D {
                            name: mname,
                            base_color: [
                                (dc[0] * df).clamp(0.0, 1.0),
                                (dc[1] * df).clamp(0.0, 1.0),
                                (dc[2] * df).clamp(0.0, 1.0),
                                op,
                            ],
                            metallic: metal,
                            roughness: rough,
                            emissive_factor: [
                                (ec[0] as f32 * ef).max(0.0),
                                (ec[1] as f32 * ef).max(0.0),
                                (ec[2] as f32 * ef).max(0.0),
                            ],
                            alpha_mode: if op < 0.98 { AlphaMode3D::Blend } else { AlphaMode3D::Opaque },
                            double_sided: true,
                            ..Default::default()
                        },
                    );
                }
                "Texture" => {
                    let mut path_refs = Vec::new();
                    for child_key in ["RelativeFilename", "FileName"] {
                        if let Some(s) = obj.child(child_key).and_then(FbxNode::first_str) {
                            if !s.is_empty() {
                                path_refs.push(s.to_string());
                            }
                        }
                    }
                    fbx_textures.insert(uid, FbxTexData { path_refs, video_uid: None });
                }
                "Video" => {
                    let vname = obj
                        .props
                        .get(1)
                        .and_then(FbxProp::as_str)
                        .map(fbx_clean_name)
                        .unwrap_or_else(|| "embedded_tex".into());
                    let mut path_refs = Vec::new();
                    for child_key in ["RelativeFilename", "FileName"] {
                        if let Some(s) = obj.child(child_key).and_then(FbxNode::first_str) {
                            if !s.is_empty() {
                                path_refs.push(s.to_string());
                            }
                        }
                    }
                    let content = obj
                        .child("Content")
                        .and_then(|c| c.props.first())
                        .and_then(|p| match p {
                            FbxProp::Bytes(b) if !b.is_empty() => Some(b.clone()),
                            _ => None,
                        });
                    fbx_videos.insert(uid, FbxVideoData { path_refs, content, name: vname });
                }
                "AnimationStack" => {
                    if let Some(s) = obj.props.get(1).and_then(FbxProp::as_str).or_else(|| obj.first_str()) {
                        let clean = fbx_clean_name(s);
                        if !clean.is_empty() {
                            anim_names.push(clean);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Build Connections graph (OO and OP links)
    let mut model_to_geoms: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut model_to_mats: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut mat_to_tex_ops: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
    let mut child_to_parent: HashMap<i64, i64> = HashMap::new();

    if let Some(conns) = root_nodes.iter().find(|n| n.name == "Connections") {
        for c in conns.children_named("C") {
            let kind = c.first_str().unwrap_or("");
            let (Some(src_id), Some(dst_id)) = (
                c.props.get(1).and_then(FbxProp::as_i64),
                c.props.get(2).and_then(FbxProp::as_i64),
            ) else {
                continue;
            };
            let prop_name = c.props.get(3).and_then(FbxProp::as_str).unwrap_or("").to_string();
            if models.contains_key(&src_id) && models.contains_key(&dst_id) {
                child_to_parent.insert(src_id, dst_id);
            } else if geometries.contains_key(&src_id) && models.contains_key(&dst_id) {
                model_to_geoms.entry(dst_id).or_default().push(src_id);
            } else if fbx_materials.contains_key(&src_id) && models.contains_key(&dst_id) {
                model_to_mats.entry(dst_id).or_default().push(src_id);
            } else if fbx_textures.contains_key(&src_id) && fbx_materials.contains_key(&dst_id) {
                let slot = if kind == "OP" { prop_name } else { "DiffuseColor".into() };
                mat_to_tex_ops.entry(dst_id).or_default().push((src_id, slot));
            } else if fbx_videos.contains_key(&src_id) {
                if let Some(tx) = fbx_textures.get_mut(&dst_id) {
                    if tx.video_uid.is_none() {
                        tx.video_uid = Some(src_id);
                    }
                }
            }
        }
    }

    // Wire parent-child hierarchy (protect against cycles).
    for (&child_uid, &parent_uid) in &child_to_parent {
        if let (Some(cm), Some(pm)) = (models.get(&child_uid), models.get(&parent_uid)) {
            if cm.scene_node_idx != pm.scene_node_idx {
                let mut cur = Some(pm.scene_node_idx);
                let mut creates_cycle = false;
                let mut hops = 0usize;
                while let Some(ci) = cur {
                    if ci == cm.scene_node_idx || hops > nodes.len() {
                        creates_cycle = true;
                        break;
                    }
                    cur = nodes[ci].parent;
                    hops += 1;
                }
                if !creates_cycle {
                    nodes[cm.scene_node_idx].parent = Some(pm.scene_node_idx);
                }
            }
        }
    }

    // Load textures (prefer embedded Video Content bytes, fall back to disk relative/nearby match).
    let model_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut textures: Vec<Texture3D> = Vec::new();
    let mut tex_uid_cache: HashMap<i64, usize> = HashMap::new();
    let mut load_fbx_tex = |tuid: i64| -> Option<usize> {
        if let Some(&tid) = tex_uid_cache.get(&tuid) {
            return Some(tid);
        }
        let tx = fbx_textures.get(&tuid)?;
        if let Some(vuid) = tx.video_uid {
            if let Some(vid) = fbx_videos.get(&vuid) {
                if let Some(ref raw) = vid.content {
                    if let Ok(img) = image::load_from_memory(raw) {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        let tid = textures.len();
                        textures.push(Texture3D {
                            name: vid.name.clone(),
                            width: w,
                            height: h,
                            rgba: rgba.into_raw(),
                            source: "embedded".into(),
                            wrap_s: WRAP_REPEAT,
                            wrap_t: WRAP_REPEAT,
                        });
                        tex_uid_cache.insert(tuid, tid);
                        return Some(tid);
                    }
                }
                for pref in &vid.path_refs {
                    if let Some(tp) = find_matching_texture(pref, model_dir, nearby) {
                        if let Ok(img) = image::open(&tp) {
                            let rgba = img.to_rgba8();
                            let (w, h) = rgba.dimensions();
                            let tid = textures.len();
                            textures.push(Texture3D {
                                name: tp.file_name().and_then(|s| s.to_str()).unwrap_or("tex").into(),
                                width: w,
                                height: h,
                                rgba: rgba.into_raw(),
                                source: tp.to_string_lossy().into(),
                                wrap_s: WRAP_REPEAT,
                                wrap_t: WRAP_REPEAT,
                            });
                            tex_uid_cache.insert(tuid, tid);
                            return Some(tid);
                        }
                    }
                }
            }
        }
        for pref in &tx.path_refs {
            if let Some(tp) = find_matching_texture(pref, model_dir, nearby) {
                if let Ok(img) = image::open(&tp) {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let tid = textures.len();
                    textures.push(Texture3D {
                        name: tp.file_name().and_then(|s| s.to_str()).unwrap_or("tex").into(),
                        width: w,
                        height: h,
                        rgba: rgba.into_raw(),
                        source: tp.to_string_lossy().into(),
                        wrap_s: WRAP_REPEAT,
                        wrap_t: WRAP_REPEAT,
                    });
                    tex_uid_cache.insert(tuid, tid);
                    return Some(tid);
                }
            }
        }
        None
    };

    // Finalize materials & attach connected textures by property slot.
    let mut mat_uids_sorted: Vec<i64> = fbx_materials.keys().copied().collect();
    mat_uids_sorted.sort_unstable();
    for muid in mat_uids_sorted {
        let Some(mut mat) = fbx_materials.remove(&muid) else { continue };
        if let Some(links) = mat_to_tex_ops.get(&muid) {
            for &(tuid, ref prop) in links {
                let Some(tid) = load_fbx_tex(tuid) else { continue };
                let pl = prop.to_ascii_lowercase();
                if pl.contains("normal") || pl.contains("bump") {
                    if mat.normal_tex.is_none() {
                        mat.normal_tex = Some(tid);
                    }
                } else if pl.contains("emissive") {
                    if mat.emissive_tex.is_none() {
                        mat.emissive_tex = Some(tid);
                    }
                } else if pl.contains("rough") || pl.contains("metal") || pl.contains("shin") || pl.contains("specular") {
                    if mat.metallic_roughness_tex.is_none() {
                        mat.metallic_roughness_tex = Some(tid);
                    }
                } else if pl.contains("transpar") || pl.contains("opacity") || pl.contains("alpha") || pl.contains("displac") || pl.contains("reflect") || pl.contains("ambient") {
                    // Ignore non-albedo auxiliary maps so they don't overwrite DiffuseColor.
                } else if mat.diffuse_tex.is_none() {
                    mat.diffuse_tex = Some(tid);
                    mat.base_color = [1.0, 1.0, 1.0, mat.base_color[3]];
                }
            }
        }
        let idx = materials.len();
        materials.push(mat);
        mat_uid_to_idx.insert(muid, idx);
    }

    // If no material got a diffuse texture via Connections, attach the first standalone Texture/Video entry.
    let no_diffuse_mat = materials.iter().all(|m| m.diffuse_tex.is_none());
    let fallback_tex_tid = if no_diffuse_mat {
        let mut found = None;
        for &tuid in fbx_textures.keys() {
            if let Some(tid) = load_fbx_tex(tuid) {
                found = Some(tid);
                break;
            }
        }
        found
    } else {
        None
    };
    drop(load_fbx_tex);
    if let Some(tid) = fallback_tex_tid {
        if materials.is_empty() {
            materials.push(Material3D {
                name: "FBX Material 1".into(),
                base_color: [1.0, 1.0, 1.0, 1.0],
                diffuse_tex: Some(tid),
                double_sided: true,
                ..Default::default()
            });
        } else {
            materials[0].diffuse_tex = Some(tid);
            materials[0].base_color = [1.0, 1.0, 1.0, materials[0].base_color[3]];
        }
    }

    // Emit SubMeshes for every connected Model -> Geometry (supports instanced meshes!).
    let mut meshes: Vec<SubMesh> = Vec::new();
    let mut used_geoms: HashSet<i64> = HashSet::new();
    for muid in &model_order {
        let Some(model) = models.get(muid) else { continue };
        let Some(g_list) = model_to_geoms.get(muid) else { continue };
        let mat_slots: Vec<usize> = model_to_mats
            .get(muid)
            .map(|list| list.iter().filter_map(|id| mat_uid_to_idx.get(id).copied()).collect())
            .unwrap_or_default();
        for &guid in g_list {
            let Some(geom) = geometries.get(&guid) else { continue };
            used_geoms.insert(guid);
            let gm = if model.has_geom_mat { Some(model.geom_mat) } else { None };
            meshes.extend(build_fbx_submeshes(
                geom,
                &model.name,
                &mat_slots,
                Some(model.scene_node_idx),
                gm,
            ));
        }
    }

    // Graceful fallback: emit any unlinked Geometry nodes at origin so partial/minimal FBX still renders.
    for guid in &geom_order {
        if used_geoms.contains(guid) {
            continue;
        }
        if let Some(geom) = geometries.get(guid) {
            let fallback_mats: Vec<usize> = (0..materials.len()).collect();
            meshes.extend(build_fbx_submeshes(
                geom,
                &geom.name,
                &fallback_mats,
                z_up_root,
                None,
            ));
        }
    }

    let mut extra_notes = vec![
        ("FBX FORMAT".into(), version_label),
        ("MESHES".into(), format!("{}", meshes.len())),
        ("NODES".into(), format!("{}", nodes.len())),
        ("MATERIALS".into(), format!("{}", materials.len())),
    ];
    if !anim_names.is_empty() {
        extra_notes.push(("ANIM STACKS".into(), anim_names.join(", ")));
    }
    let notice = if meshes.is_empty() {
        Some("FBX container parsed — no polygon geometry found".into())
    } else {
        None
    };

    Ok(LoadedModel3D {
        kind: Model3DKind::Fbx,
        format_label: String::new(),
        meshes,
        materials,
        textures,
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes,
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes,
        decode_notice: notice,
    })
}

fn parse_fbx_bin_nodes(
    bytes: &[u8],
    cur: &mut usize,
    end_limit: usize,
    is_64: bool,
    depth: usize,
) -> Vec<FbxNode> {
    let mut out = Vec::new();
    if depth >= MAX_FBX_DEPTH {
        return out;
    }
    let hdr_size = if is_64 { 25 } else { 13 };
    let null_len = hdr_size;
    while *cur + hdr_size <= end_limit {
        let (end_off, num_props, prop_list_len, name_len) = read_fbx_hdr(bytes, cur, is_64);
        if end_off == 0 {
            break;
        }
        if *cur + name_len > end_limit || end_off > end_limit || end_off < *cur + name_len {
            break;
        }
        let name = String::from_utf8_lossy(&bytes[*cur..*cur + name_len]).to_string();
        *cur += name_len;
        let props_start = *cur;
        let props_end = (props_start + prop_list_len).min(end_off);
        let props = parse_fbx_bin_props(bytes, props_start, props_end, num_props);
        *cur = props_end;

        let children = if *cur + null_len <= end_off {
            parse_fbx_bin_nodes(bytes, cur, end_off, is_64, depth + 1)
        } else {
            Vec::new()
        };
        out.push(FbxNode { name, props, children });
        *cur = end_off;
    }
    out
}

fn parse_fbx_bin_props(bytes: &[u8], start: usize, end: usize, num_props: usize) -> Vec<FbxProp> {
    let mut out = Vec::with_capacity(num_props.min(64));
    let mut cur = start;
    for _ in 0..num_props {
        if cur >= end {
            break;
        }
        let ty = bytes[cur];
        cur += 1;
        match ty {
            b'Y' if cur + 2 <= end => {
                out.push(FbxProp::I16(i16::from_le_bytes([bytes[cur], bytes[cur + 1]])));
                cur += 2;
            }
            b'C' if cur + 1 <= end => {
                out.push(FbxProp::Bool(bytes[cur] != 0));
                cur += 1;
            }
            b'I' if cur + 4 <= end => {
                out.push(FbxProp::I32(i32::from_le_bytes([
                    bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3],
                ])));
                cur += 4;
            }
            b'F' if cur + 4 <= end => {
                out.push(FbxProp::F32(f32::from_le_bytes([
                    bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3],
                ])));
                cur += 4;
            }
            b'D' if cur + 8 <= end => {
                out.push(FbxProp::F64(f64::from_le_bytes([
                    bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3],
                    bytes[cur + 4], bytes[cur + 5], bytes[cur + 6], bytes[cur + 7],
                ])));
                cur += 8;
            }
            b'L' if cur + 8 <= end => {
                out.push(FbxProp::I64(i64::from_le_bytes([
                    bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3],
                    bytes[cur + 4], bytes[cur + 5], bytes[cur + 6], bytes[cur + 7],
                ])));
                cur += 8;
            }
            b'S' if cur + 4 <= end => {
                let len = u32_le(bytes, cur) as usize;
                cur += 4;
                if cur + len > end {
                    break;
                }
                out.push(FbxProp::Str(String::from_utf8_lossy(&bytes[cur..cur + len]).into_owned()));
                cur += len;
            }
            b'R' if cur + 4 <= end => {
                let len = u32_le(bytes, cur) as usize;
                cur += 4;
                if cur + len > end {
                    break;
                }
                out.push(FbxProp::Bytes(bytes[cur..cur + len].to_vec()));
                cur += len;
            }
            b'f' | b'd' | b'i' | b'l' | b'b' | b'c' if cur + 12 <= end => {
                let arr_len = u32_le(bytes, cur) as usize;
                let encoding = u32_le(bytes, cur + 4);
                let comp_len = u32_le(bytes, cur + 8) as usize;
                cur += 12;
                if cur + comp_len > end {
                    break;
                }
                let slice = &bytes[cur..cur + comp_len];
                cur += comp_len;
                let raw = if encoding == 1 {
                    let mut dec = ZlibDecoder::new(slice).take(MAX_FBX_ARRAY_BYTES as u64);
                    let mut buf = Vec::new();
                    if dec.read_to_end(&mut buf).is_err() {
                        break;
                    }
                    buf
                } else {
                    slice.to_vec()
                };
                match ty {
                    b'd' => out.push(FbxProp::F64Arr(
                        raw.chunks_exact(8)
                            .take(arr_len)
                            .map(|c| f64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
                            .collect(),
                    )),
                    b'f' => out.push(FbxProp::F64Arr(
                        raw.chunks_exact(4)
                            .take(arr_len)
                            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64)
                            .collect(),
                    )),
                    b'i' => out.push(FbxProp::I32Arr(
                        raw.chunks_exact(4)
                            .take(arr_len)
                            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                            .collect(),
                    )),
                    b'l' => out.push(FbxProp::I64Arr(
                        raw.chunks_exact(8)
                            .take(arr_len)
                            .map(|c| i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
                            .collect(),
                    )),
                    _ => {}
                }
            }
            _ => break,
        }
    }
    out
}

fn read_fbx_hdr(bytes: &[u8], cur: &mut usize, is_64: bool) -> (usize, usize, usize, usize) {
    if is_64 {
        let e = u64_le(bytes, *cur) as usize;
        let np = u64_le(bytes, *cur + 8) as usize;
        let pl = u64_le(bytes, *cur + 16) as usize;
        let nl = bytes[*cur + 24] as usize;
        *cur += 25;
        (e, np, pl, nl)
    } else {
        let e = u32_le(bytes, *cur) as usize;
        let np = u32_le(bytes, *cur + 4) as usize;
        let pl = u32_le(bytes, *cur + 8) as usize;
        let nl = bytes[*cur + 12] as usize;
        *cur += 13;
        (e, np, pl, nl)
    }
}

// Recursive ASCII FBX parser producing the exact same FbxNode tree as Binary FBX.
fn parse_fbx_ascii_doc(text: &str) -> Vec<FbxNode> {
    let b = text.as_bytes();
    let mut i = 0usize;
    parse_fbx_ascii_block(b, &mut i, false, 0)
}

fn skip_fbx_ascii_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() {
        match b[*i] {
            b' ' | b'\t' | b'\r' | b'\n' => *i += 1,
            b';' => {
                while *i < b.len() && b[*i] != b'\n' {
                    *i += 1;
                }
            }
            _ => break,
        }
    }
}

fn parse_fbx_ascii_block(b: &[u8], i: &mut usize, in_brace: bool, depth: usize) -> Vec<FbxNode> {
    let mut out = Vec::new();
    if depth >= MAX_FBX_DEPTH {
        return out;
    }
    while *i < b.len() {
        skip_fbx_ascii_ws(b, i);
        if *i >= b.len() {
            break;
        }
        if b[*i] == b'}' {
            if in_brace {
                *i += 1;
            }
            break;
        }
        let name_start = *i;
        while *i < b.len() && !matches!(b[*i], b':' | b'{' | b'}' | b'\r' | b'\n' | b' ' | b'\t') {
            *i += 1;
        }
        let name = String::from_utf8_lossy(&b[name_start..*i]).trim().to_string();
        if name.is_empty() {
            *i += 1;
            continue;
        }
        skip_fbx_ascii_ws(b, i);
        if *i < b.len() && b[*i] == b':' {
            *i += 1;
        }
        let mut props = Vec::new();
        let mut children = Vec::new();
        loop {
            while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b',') {
                *i += 1;
            }
            if *i >= b.len() {
                break;
            }
            let ch = b[*i];
            if ch == b'\r' || ch == b'\n' || ch == b';' {
                skip_fbx_ascii_ws(b, i);
                if *i < b.len() && b[*i] == b'{' {
                    *i += 1;
                    children = parse_fbx_ascii_block(b, i, true, depth + 1);
                }
                break;
            }
            if ch == b'}' {
                break;
            }
            if ch == b'{' {
                *i += 1;
                children = parse_fbx_ascii_block(b, i, true, depth + 1);
                break;
            }
            if ch == b'*' {
                // Array length header: *N { a: ... }
                *i += 1;
                while *i < b.len() && b[*i].is_ascii_digit() {
                    *i += 1;
                }
                skip_fbx_ascii_ws(b, i);
                if *i < b.len() && b[*i] == b'{' {
                    *i += 1;
                    skip_fbx_ascii_ws(b, i);
                    if *i + 2 <= b.len() && b[*i] == b'a' && b[*i + 1] == b':' {
                        *i += 2;
                    }
                    let arr_start = *i;
                    while *i < b.len() && b[*i] != b'}' {
                        *i += 1;
                    }
                    let slice = String::from_utf8_lossy(&b[arr_start..*i]);
                    if *i < b.len() && b[*i] == b'}' {
                        *i += 1;
                    }
                    if matches!(
                        name.as_str(),
                        "PolygonVertexIndex" | "NormalsIndex" | "UVIndex" | "ColorIndex" | "Materials"
                    ) {
                        let vals: Vec<i32> = slice
                            .split(|c: char| c == ',' || c.is_whitespace())
                            .filter_map(|s| s.parse::<i32>().ok())
                            .collect();
                        props.push(FbxProp::I32Arr(vals));
                    } else {
                        let vals: Vec<f64> = slice
                            .split(|c: char| c == ',' || c.is_whitespace())
                            .filter_map(|s| s.parse::<f64>().ok())
                            .collect();
                        props.push(FbxProp::F64Arr(vals));
                    }
                }
                break;
            }
            if ch == b'"' {
                *i += 1;
                let s0 = *i;
                while *i < b.len() && b[*i] != b'"' {
                    *i += 1;
                }
                let s = String::from_utf8_lossy(&b[s0..*i]).into_owned();
                if *i < b.len() {
                    *i += 1;
                }
                props.push(FbxProp::Str(s));
            } else {
                let t0 = *i;
                while *i < b.len() && !matches!(b[*i], b',' | b' ' | b'\t' | b'\r' | b'\n' | b'{' | b'}') {
                    *i += 1;
                }
                let tok = String::from_utf8_lossy(&b[t0..*i]);
                if let Ok(iv) = tok.parse::<i64>() {
                    props.push(FbxProp::I64(iv));
                } else if let Ok(fv) = tok.parse::<f64>() {
                    props.push(FbxProp::F64(fv));
                } else if !tok.is_empty() {
                    props.push(FbxProp::Str(tok.into_owned()));
                }
            }
        }
        out.push(FbxNode { name, props, children });
    }
    out
}

// ============================================================================
// 7. 3D Studio (.3ds) Binary Chunk Decoder
// ============================================================================

fn decode_3ds(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    let mut meshes = Vec::new();
    let mut tex_names = Vec::new();
    let mut cur_verts: Vec<[f32; 3]> = Vec::new();
    let mut cur_uvs: Vec<[f32; 2]> = Vec::new();
    let mut cur_idx: Vec<u32> = Vec::new();

    fn walk_3ds(
        b: &[u8],
        start: usize,
        end: usize,
        meshes: &mut Vec<SubMesh>,
        tex_names: &mut Vec<String>,
        cur_verts: &mut Vec<[f32; 3]>,
        cur_uvs: &mut Vec<[f32; 2]>,
        cur_idx: &mut Vec<u32>,
    ) {
        let mut p = start;
        while p + 6 <= end {
            let id = u16::from_le_bytes([b[p], b[p + 1]]);
            let len = u32_le(b, p + 2) as usize;
            if len < 6 || p + len > end {
                break;
            }
            let c_start = p + 6;
            let c_end = p + len;
            match id {
                0x4D4D | 0x3D3D | 0x4100 | 0xAFFF | 0xA200 => {
                    walk_3ds(b, c_start, c_end, meshes, tex_names, cur_verts, cur_uvs, cur_idx);
                }
                0x4000 => {
                    let mut n_end = c_start;
                    while n_end < c_end && b[n_end] != 0 {
                        n_end += 1;
                    }
                    let obj_name = String::from_utf8_lossy(&b[c_start..n_end]).to_string();
                    cur_verts.clear();
                    cur_uvs.clear();
                    cur_idx.clear();
                    walk_3ds(
                        b,
                        (n_end + 1).min(c_end),
                        c_end,
                        meshes,
                        tex_names,
                        cur_verts,
                        cur_uvs,
                        cur_idx,
                    );
                    if !cur_verts.is_empty() {
                        meshes.push(SubMesh {
                            name: if obj_name.is_empty() { "3DS Mesh".into() } else { obj_name },
                            positions: cur_verts.clone(),
                            normals: Vec::new(),
                            uvs: cur_uvs.clone(),
                            colors: Vec::new(),
                            indices: cur_idx.clone(),
                            material_idx: None,
                            node_idx: None,
                            skin_idx: None,
                            skin_joints: Vec::new(),
                            skin_weights: Vec::new(),
                            morph_frames: Vec::new(),
                            ..Default::default()
                        });
                    }
                }
                0x4110 if c_start + 2 <= c_end => {
                    let cnt = u16::from_le_bytes([b[c_start], b[c_start + 1]]) as usize;
                    let mut q = c_start + 2;
                    for _ in 0..cnt {
                        if q + 12 > c_end { break; }
                        cur_verts.push([f32_le(b, q), f32_le(b, q + 8), f32_le(b, q + 4)]);
                        q += 12;
                    }
                }
                0x4120 if c_start + 2 <= c_end => {
                    let cnt = u16::from_le_bytes([b[c_start], b[c_start + 1]]) as usize;
                    let mut q = c_start + 2;
                    for _ in 0..cnt {
                        if q + 8 > c_end { break; }
                        let i0 = u16::from_le_bytes([b[q], b[q + 1]]) as u32;
                        let i1 = u16::from_le_bytes([b[q + 2], b[q + 3]]) as u32;
                        let i2 = u16::from_le_bytes([b[q + 4], b[q + 5]]) as u32;
                        cur_idx.extend_from_slice(&[i0, i1, i2]);
                        q += 8;
                    }
                }
                0x4140 if c_start + 2 <= c_end => {
                    let cnt = u16::from_le_bytes([b[c_start], b[c_start + 1]]) as usize;
                    let mut q = c_start + 2;
                    for _ in 0..cnt {
                        if q + 8 > c_end { break; }
                        cur_uvs.push([f32_le(b, q), 1.0 - f32_le(b, q + 4)]);
                        q += 8;
                    }
                }
                0xA300 => {
                    let mut n_end = c_start;
                    while n_end < c_end && b[n_end] != 0 {
                        n_end += 1;
                    }
                    let tname = String::from_utf8_lossy(&b[c_start..n_end]).to_string();
                    if !tname.is_empty() {
                        tex_names.push(tname);
                    }
                }
                _ => {}
            }
            p = c_end;
        }
    }

    walk_3ds(
        bytes,
        0,
        bytes.len(),
        &mut meshes,
        &mut tex_names,
        &mut cur_verts,
        &mut cur_uvs,
        &mut cur_idx,
    );

    let model_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    for tn in &tex_names {
        if let Some(tp) = find_matching_texture(tn, model_dir, nearby) {
            if let Ok(img) = image::open(&tp) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let tid = textures.len();
                textures.push(Texture3D {
                    name: tn.clone(),
                    width: w,
                    height: h,
                    rgba: rgba.into_raw(),
                    source: tp.to_string_lossy().into(),
                    wrap_s: WRAP_REPEAT,
            wrap_t: WRAP_REPEAT,
                });
                materials.push(Material3D {
                    name: format!("3DS Mat {}", tid + 1),
                    base_color: [1.0; 4],
                    diffuse_tex: Some(tid),
                    ..Default::default()
                });
            }
        }
    }
    if !materials.is_empty() {
        for m in &mut meshes {
            m.material_idx = Some(0);
        }
    }

    Ok(LoadedModel3D {
        kind: Model3DKind::ThreeDs,
        format_label: String::new(),
        meshes,
        materials,
        textures,
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("FORMAT".into(), "3D STUDIO (.3DS)".into())],
        decode_notice: None,
    })
}

// ============================================================================
// 8. COLLADA (.dae) XML Decoder
// ============================================================================

fn decode_dae(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let text = String::from_utf8_lossy(bytes);
    let mut reader = Reader::from_str(&text);
    reader.config_mut().trim_text(true);

    let mut meshes = Vec::new();
    let mut img_refs = Vec::new();
    let mut cur_floats: Vec<f32> = Vec::new();
    let mut cur_tag = String::new();
    let mut cur_id = String::new();
    let mut float_arrays: HashMap<String, Vec<f32>> = HashMap::new();
    let mut in_p = false;
    let mut prim_inputs = 1usize;
    let mut cur_positions: Vec<[f32; 3]> = Vec::new();
    let mut cur_indices: Vec<u32> = Vec::new();

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                cur_tag = name.clone();
                if name == "float_array" {
                    cur_id = e
                        .attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == b"id")
                        .map(|a| String::from_utf8_lossy(&a.value).to_string())
                        .unwrap_or_default();
                } else if name == "triangles" || name == "polylist" {
                    prim_inputs = 0;
                } else if name == "input" {
                    prim_inputs += 1;
                } else if name == "p" {
                    in_p = true;
                }
            }
            Ok(Event::Text(e)) => {
                if let Ok(t) = e.unescape() {
                    if cur_tag == "float_array" {
                        let vals: Vec<f32> = t
                            .split_whitespace()
                            .filter_map(|s| s.parse::<f32>().ok())
                            .collect();
                        if cur_id.to_ascii_lowercase().contains("position")
                            || (cur_positions.is_empty() && vals.len() >= 9)
                        {
                            cur_floats = vals.clone();
                        }
                        float_arrays.insert(cur_id.clone(), vals);
                    } else if cur_tag == "init_from" {
                        let s = t.trim().to_string();
                        if s.contains('.') {
                            img_refs.push(s);
                        }
                    } else if in_p {
                        let stride = prim_inputs.max(1);
                        let p_vals: Vec<u32> = t
                            .split_whitespace()
                            .filter_map(|s| s.parse::<u32>().ok())
                            .collect();
                        for chunk in p_vals.chunks(stride) {
                            if let Some(&vi) = chunk.first() {
                                cur_indices.push(vi);
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "p" {
                    in_p = false;
                } else if name == "mesh" && !cur_floats.is_empty() {
                    let positions: Vec<[f32; 3]> = cur_floats
                        .chunks_exact(3)
                        .map(|c| [c[0], c[1], c[2]])
                        .collect();
                    let indices = if cur_indices.len() >= 3 {
                        cur_indices.clone()
                    } else {
                        (0..positions.len() as u32).collect()
                    };
                    meshes.push(SubMesh {
                        name: format!("COLLADA Mesh {}", meshes.len() + 1),
                        positions,
                        normals: Vec::new(),
                        uvs: Vec::new(),
                        colors: Vec::new(),
                        indices,
                        material_idx: None,
                        node_idx: None,
                        skin_idx: None,
                        skin_joints: Vec::new(),
                        skin_weights: Vec::new(),
                        morph_frames: Vec::new(),
                        ..Default::default()
                    });
                    cur_floats.clear();
                    cur_indices.clear();
                    cur_positions.clear();
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let model_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    for iref in &img_refs {
        if let Some(tp) = find_matching_texture(iref, model_dir, nearby) {
            if let Ok(img) = image::open(&tp) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let tid = textures.len();
                textures.push(Texture3D {
                    name: tp.file_name().and_then(|s| s.to_str()).unwrap_or("tex").into(),
                    width: w,
                    height: h,
                    rgba: rgba.into_raw(),
                    source: tp.to_string_lossy().into(),
                    wrap_s: WRAP_REPEAT,
            wrap_t: WRAP_REPEAT,
                });
                materials.push(Material3D {
                    name: format!("COLLADA Mat {}", tid + 1),
                    base_color: [1.0; 4],
                    diffuse_tex: Some(tid),
                    ..Default::default()
                });
            }
        }
    }

    Ok(LoadedModel3D {
        kind: Model3DKind::Collada,
        format_label: String::new(),
        meshes,
        materials,
        textures,
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("FORMAT".into(), "COLLADA XML (.DAE)".into())],
        decode_notice: None,
    })
}

// ============================================================================
// 9. BVH Motion Capture Skeleton & Animation Decoder
// ============================================================================

fn decode_bvh(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut nodes: Vec<SceneNode3D> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut node_channels: Vec<(usize, Vec<String>)> = Vec::new();
    let mut in_motion = false;
    let mut frame_time = 1.0f32 / 30.0;
    let mut frames: Vec<Vec<f32>> = Vec::new();

    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.eq_ignore_ascii_case("MOTION") {
            in_motion = true;
            continue;
        }
        if !in_motion {
            let parts: Vec<&str> = t.split_whitespace().collect();
            match parts[0] {
                "ROOT" | "JOINT" => {
                    let name = parts.get(1).copied().unwrap_or("Joint").to_string();
                    let parent = stack.last().copied();
                    let idx = nodes.len();
                    nodes.push(SceneNode3D {
                        name,
                        parent,
                        rest_t: [0.0; 3],
                        rest_r: [0.0, 0.0, 0.0, 1.0],
                        rest_s: [1.0; 3],
                        local_matrix: None,
                        is_joint: true,
                    });
                    stack.push(idx);
                }
                "End" => {
                    let parent = stack.last().copied();
                    let idx = nodes.len();
                    nodes.push(SceneNode3D {
                        name: "End Site".into(),
                        parent,
                        rest_t: [0.0; 3],
                        rest_r: [0.0, 0.0, 0.0, 1.0],
                        rest_s: [1.0; 3],
                        local_matrix: None,
                        is_joint: true,
                    });
                    stack.push(idx);
                }
                "OFFSET" if parts.len() >= 4 => {
                    if let Some(&idx) = stack.last() {
                        nodes[idx].rest_t = [
                            parts[1].parse().unwrap_or(0.0),
                            parts[2].parse().unwrap_or(0.0),
                            parts[3].parse().unwrap_or(0.0),
                        ];
                    }
                }
                "CHANNELS" if parts.len() >= 2 => {
                    if let Some(&idx) = stack.last() {
                        let chs: Vec<String> = parts[2..].iter().map(|s| s.to_string()).collect();
                        node_channels.push((idx, chs));
                    }
                }
                "}" => {
                    stack.pop();
                }
                _ => {}
            }
        } else if t.starts_with("Frame Time:") {
            frame_time = t
                .trim_start_matches("Frame Time:")
                .trim()
                .parse::<f32>()
                .unwrap_or(1.0 / 30.0)
                .max(0.001);
        } else if !t.starts_with("Frames:") {
            let vals: Vec<f32> = t
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if !vals.is_empty() {
                frames.push(vals);
            }
        }
    }

    let mut animations = Vec::new();
    if !frames.is_empty() {
        let times: Vec<f32> = (0..frames.len()).map(|i| i as f32 * frame_time).collect();
        let duration = times.last().copied().unwrap_or(1.0).max(0.01);
        let mut channels = Vec::new();
        let mut col = 0usize;
        for (nidx, chs) in &node_channels {
            let count = chs.len();
            let mut has_pos = false;
            let mut has_rot = false;
            for c in chs {
                if c.contains("position") { has_pos = true; }
                if c.contains("rotation") { has_rot = true; }
            }
            if has_pos {
                let mut t_vals = Vec::with_capacity(frames.len());
                for f in &frames {
                    let mut v = nodes[*nidx].rest_t;
                    for (ci, cname) in chs.iter().enumerate() {
                        let val = f.get(col + ci).copied().unwrap_or(0.0);
                        match cname.as_str() {
                            "Xposition" => v[0] = val,
                            "Yposition" => v[1] = val,
                            "Zposition" => v[2] = val,
                            _ => {}
                        }
                    }
                    t_vals.push(v);
                }
                channels.push(AnimChannel3D {
                    node_idx: *nidx,
                    times: times.clone(),
                    property: AnimProperty::Translation(t_vals),
                    interp: AnimInterpolation3D::Linear,
                });
            }
            if has_rot {
                let mut r_vals = Vec::with_capacity(frames.len());
                for f in &frames {
                    let mut q = [0.0f32, 0.0, 0.0, 1.0];
                    for (ci, cname) in chs.iter().enumerate() {
                        let deg = f.get(col + ci).copied().unwrap_or(0.0);
                        let rad = deg.to_radians();
                        let dq = match cname.as_str() {
                            "Xrotation" => quat_axis_angle([1.0, 0.0, 0.0], rad),
                            "Yrotation" => quat_axis_angle([0.0, 1.0, 0.0], rad),
                            "Zrotation" => quat_axis_angle([0.0, 0.0, 1.0], rad),
                            _ => [0.0, 0.0, 0.0, 1.0],
                        };
                        q = quat_mul(q, dq);
                    }
                    r_vals.push(normalize_quat(q));
                }
                channels.push(AnimChannel3D {
                    node_idx: *nidx,
                    times: times.clone(),
                    property: AnimProperty::Rotation(r_vals),
                    interp: AnimInterpolation3D::Linear,
                });
            }
            col += count;
        }
        animations.push(AnimationClip3D {
            name: format!("Motion Capture ({} frames)", frames.len()),
            duration,
            channels,
            morph_range: None,
        });
    }

    Ok(LoadedModel3D {
        kind: Model3DKind::Bvh,
        format_label: String::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes,
        skins: Vec::new(),
        animations,
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![
            ("MOCAP FRAMES".into(), frames.len().to_string()),
            ("FPS".into(), format!("{:.1}", 1.0 / frame_time)),
        ],
        decode_notice: None,
    })
}

// ============================================================================
// 10. Quake II MD2 Binary Animated Model Decoder
// ============================================================================

fn decode_md2(path: &Path, bytes: &[u8], nearby: &[PathBuf]) -> Result<LoadedModel3D, String> {
    if bytes.len() < 68 || &bytes[0..4] != b"IDP2" {
        return Err("Invalid MD2 header".into());
    }
    let skin_w = u32_le(bytes, 8).max(1) as f32;
    let skin_h = u32_le(bytes, 12).max(1) as f32;
    let frame_size = u32_le(bytes, 16) as usize;
    let num_verts = u32_le(bytes, 24) as usize;
    let num_st = u32_le(bytes, 28) as usize;
    let num_tris = u32_le(bytes, 32) as usize;
    let num_frames = u32_le(bytes, 40) as usize;
    let ofs_st = u32_le(bytes, 48) as usize;
    let ofs_tris = u32_le(bytes, 52) as usize;
    let ofs_frames = u32_le(bytes, 56) as usize;

    let mut raw_uvs = Vec::with_capacity(num_st);
    for i in 0..num_st {
        let o = ofs_st + i * 4;
        if o + 4 > bytes.len() { break; }
        let s = i16::from_le_bytes([bytes[o], bytes[o + 1]]) as f32 / skin_w;
        let t = i16::from_le_bytes([bytes[o + 2], bytes[o + 3]]) as f32 / skin_h;
        raw_uvs.push([s, t]);
    }

    let mut tri_v = Vec::with_capacity(num_tris * 3);
    let mut tri_uv = Vec::with_capacity(num_tris * 3);
    for i in 0..num_tris {
        let o = ofs_tris + i * 12;
        if o + 12 > bytes.len() { break; }
        for k in 0..3 {
            let vi = u16::from_le_bytes([bytes[o + k * 2], bytes[o + k * 2 + 1]]) as usize;
            let ti = u16::from_le_bytes([bytes[o + 6 + k * 2], bytes[o + 6 + k * 2 + 1]]) as usize;
            tri_v.push(vi);
            tri_uv.push(raw_uvs.get(ti).copied().unwrap_or([0.0, 0.0]));
        }
    }

    let mut morph_frames: Vec<Vec<[f32; 3]>> = Vec::with_capacity(num_frames);
    let mut frame_names: Vec<String> = Vec::with_capacity(num_frames);
    for fi in 0..num_frames {
        let fo = ofs_frames + fi * frame_size;
        if fo + 40 + num_verts * 4 > bytes.len() {
            break;
        }
        let sc = [f32_le(bytes, fo), f32_le(bytes, fo + 4), f32_le(bytes, fo + 8)];
        let tr = [f32_le(bytes, fo + 12), f32_le(bytes, fo + 16), f32_le(bytes, fo + 20)];
        let name_bytes = &bytes[fo + 24..fo + 40];
        let name_end = name_bytes.iter().position(|&b| b == 0).unwrap_or(16);
        frame_names.push(String::from_utf8_lossy(&name_bytes[..name_end]).to_string());

        let mut raw_pos = Vec::with_capacity(num_verts);
        for vi in 0..num_verts {
            let vo = fo + 40 + vi * 4;
            let x = bytes[vo] as f32 * sc[0] + tr[0];
            let y = bytes[vo + 1] as f32 * sc[1] + tr[1];
            let z = bytes[vo + 2] as f32 * sc[2] + tr[2];
            raw_pos.push([x, z, -y]);
        }
        let expanded: Vec<[f32; 3]> = tri_v
            .iter()
            .map(|&vi| raw_pos.get(vi).copied().unwrap_or([0.0; 3]))
            .collect();
        morph_frames.push(expanded);
    }

    let positions = morph_frames.first().cloned().unwrap_or_default();
    let indices: Vec<u32> = (0..positions.len() as u32).collect();

    // Group MD2 frames into named animation clips by alpha prefix
    let mut animations = Vec::new();
    let mut i = 0usize;
    while i < frame_names.len() {
        let prefix: String = frame_names[i]
            .chars()
            .take_while(|c| !c.is_ascii_digit())
            .collect();
        let start = i;
        while i + 1 < frame_names.len()
            && frame_names[i + 1]
                .chars()
                .take_while(|c| !c.is_ascii_digit())
                .collect::<String>()
                == prefix
        {
            i += 1;
        }
        let end = i;
        let fps = 10.0f32;
        let dur = ((end - start + 1) as f32 / fps).max(0.1);
        animations.push(AnimationClip3D {
            name: if prefix.is_empty() {
                format!("Clip {}", animations.len() + 1)
            } else {
                prefix
            },
            duration: dur,
            channels: Vec::new(),
            morph_range: Some((start, end, fps)),
        });
        i += 1;
    }

    let mut model = LoadedModel3D {
        kind: Model3DKind::Md2,
        format_label: String::new(),
        meshes: vec![SubMesh {
            name: "MD2 Model".into(),
            positions,
            normals: Vec::new(),
            uvs: tri_uv,
            colors: Vec::new(),
            indices,
            material_idx: None,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames,
            ..Default::default()
        }],
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations,
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("KEYFRAMES".into(), num_frames.to_string())],
        decode_notice: None,
    };
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    if let Some(tp) = pick_best_nearby_texture(nearby, &stem) {
        if let Some(tid) = model.load_external_texture(&tp) {
            model.materials.push(Material3D {
                name: "MD2 Skin".into(),
                base_color: [1.0; 4],
                diffuse_tex: Some(tid),
                ..Default::default()
            });
            model.meshes[0].material_idx = Some(0);
        }
    }
    Ok(model)
}

// ============================================================================
// 11. Source SMD, X3D/VRML, USD/USDZ, LWO & Generic 3D Decoders
// ============================================================================

fn decode_smd(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut nodes = Vec::new();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut section = "";

    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        if matches!(t, "nodes" | "skeleton" | "triangles" | "end") {
            section = t;
            continue;
        }
        if section == "nodes" {
            let parts: Vec<&str> = t.split_whitespace().collect();
            if parts.len() >= 3 {
                let parent = parts.last().and_then(|s| s.parse::<i32>().ok()).and_then(|p| {
                    if p >= 0 { Some(p as usize) } else { None }
                });
                let name = parts[1].trim_matches('"').to_string();
                nodes.push(SceneNode3D {
                    name,
                    parent,
                    rest_t: [0.0; 3],
                    rest_r: [0.0, 0.0, 0.0, 1.0],
                    rest_s: [1.0; 3],
                    local_matrix: None,
                    is_joint: true,
                });
            }
        } else if section == "triangles" {
            let vals: Vec<f32> = t
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if vals.len() >= 9 {
                positions.push([vals[1], vals[3], -vals[2]]);
                normals.push([vals[4], vals[6], -vals[5]]);
                uvs.push([vals[7], 1.0 - vals[8]]);
            }
        }
    }
    let indices: Vec<u32> = (0..positions.len() as u32).collect();
    let meshes = if positions.is_empty() {
        Vec::new()
    } else {
        vec![SubMesh {
            name: "SMD Mesh".into(),
            positions,
            normals,
            uvs,
            colors: Vec::new(),
            indices,
            material_idx: None,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        }]
    };
    Ok(LoadedModel3D {
        kind: Model3DKind::Smd,
        format_label: String::new(),
        meshes,
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes,
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("FORMAT".into(), "SOURCE ENGINE SMD".into())],
        decode_notice: None,
    })
}

fn decode_x3d_vrml(bytes: &[u8], kind: Model3DKind) -> Result<LoadedModel3D, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut positions = Vec::new();
    let mut indices = Vec::new();

    // Extract Coordinate point='...' or point [ ... ]
    if let Some(p_idx) = text.find("point") {
        let rest = &text[p_idx + 5..];
        let body = if let Some(s) = rest.find('\'').or_else(|| rest.find('"')) {
            let q = rest.as_bytes()[s] as char;
            let after = &rest[s + 1..];
            &after[..after.find(q).unwrap_or(after.len())]
        } else if let Some(s) = rest.find('[') {
            let after = &rest[s + 1..];
            &after[..after.find(']').unwrap_or(after.len())]
        } else {
            ""
        };
        let vals: Vec<f32> = body
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter_map(|s| s.parse::<f32>().ok())
            .collect();
        for c in vals.chunks_exact(3) {
            positions.push([c[0], c[1], c[2]]);
        }
    }
    if let Some(c_idx) = text.find("coordIndex") {
        let rest = &text[c_idx + 10..];
        let body = if let Some(s) = rest.find('\'').or_else(|| rest.find('"')) {
            let q = rest.as_bytes()[s] as char;
            let after = &rest[s + 1..];
            &after[..after.find(q).unwrap_or(after.len())]
        } else if let Some(s) = rest.find('[') {
            let after = &rest[s + 1..];
            &after[..after.find(']').unwrap_or(after.len())]
        } else {
            ""
        };
        let mut poly = Vec::new();
        for tok in body.split(|c: char| c == ',' || c.is_whitespace()) {
            if let Ok(v) = tok.parse::<i32>() {
                if v < 0 {
                    for k in 1..poly.len().saturating_sub(1) {
                        indices.push(poly[0]);
                        indices.push(poly[k]);
                        indices.push(poly[k + 1]);
                    }
                    poly.clear();
                } else {
                    poly.push(v as u32);
                }
            }
        }
    }

    let meshes = if positions.is_empty() {
        Vec::new()
    } else {
        vec![SubMesh {
            name: "X3D/VRML Mesh".into(),
            positions,
            normals: Vec::new(),
            uvs: Vec::new(),
            colors: Vec::new(),
            indices,
            material_idx: None,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        }]
    };
    Ok(LoadedModel3D {
        kind,
        format_label: kind.short_badge().to_string(),
        meshes,
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("FORMAT".into(), kind.short_badge().into())],
        decode_notice: None,
    })
}

fn decode_usd(
    _path: &Path,
    bytes: &[u8],
    kind: Model3DKind,
    _nearby: &[PathBuf],
) -> Result<LoadedModel3D, String> {
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    let mut usda_text = String::new();
    let mut extra_notes = Vec::new();

    if kind == Model3DKind::Usdz || bytes.starts_with(b"PK") {
        if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) {
            extra_notes.push(("USDZ ENTRIES".into(), archive.len().to_string()));
            for i in 0..archive.len() {
                if let Ok(mut f) = archive.by_index(i) {
                    let name = f.name().to_string();
                    let low = name.to_ascii_lowercase();
                    if low.ends_with(".usda") {
                        let _ = f.read_to_string(&mut usda_text);
                    } else if TEX_EXTS.iter().any(|e| low.ends_with(&format!(".{}", e))) {
                        let mut buf = Vec::new();
                        if f.read_to_end(&mut buf).is_ok() {
                            if let Ok(img) = image::load_from_memory(&buf) {
                                let rgba = img.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                let tid = textures.len();
                                textures.push(Texture3D {
                                    name: name.clone(),
                                    width: w,
                                    height: h,
                                    rgba: rgba.into_raw(),
                                    source: "USDZ ARCHIVE".into(),
                                    wrap_s: WRAP_REPEAT,
            wrap_t: WRAP_REPEAT,
                                });
                                if materials.is_empty() {
                                    materials.push(Material3D {
                                        name: "USDZ Material".into(),
                                        base_color: [1.0; 4],
                                        diffuse_tex: Some(tid),
                                        ..Default::default()
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    } else if !bytes.starts_with(b"PXR-USDC") {
        usda_text = String::from_utf8_lossy(bytes).to_string();
    } else {
        extra_notes.push(("USD ENCODING".into(), "BINARY CRATE (PXR-USDC)".into()));
    }

    let mut meshes = Vec::new();
    if !usda_text.is_empty() {
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        if let Some(pi) = usda_text.find("point3f[] points") {
            let rest = &usda_text[pi..];
            if let (Some(a), Some(b)) = (rest.find('['), rest.find(']')) {
                let vals: Vec<f32> = rest[a + 1..b]
                    .split(|c: char| matches!(c, '(' | ')' | ',' | ' ' | '\t' | '\n' | '\r'))
                    .filter_map(|s| s.parse::<f32>().ok())
                    .collect();
                for c in vals.chunks_exact(3) {
                    positions.push([c[0], c[1], c[2]]);
                }
            }
        }
        if let Some(ii) = usda_text.find("int[] faceVertexIndices") {
            let rest = &usda_text[ii..];
            if let (Some(a), Some(b)) = (rest.find('['), rest.find(']')) {
                indices = rest[a + 1..b]
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter_map(|s| s.parse::<u32>().ok())
                    .collect();
            }
        }
        if !positions.is_empty() {
            meshes.push(SubMesh {
                name: "USD Mesh".into(),
                positions,
                normals: Vec::new(),
                uvs: Vec::new(),
                colors: Vec::new(),
                indices,
                material_idx: if materials.is_empty() { None } else { Some(0) },
                node_idx: None,
                skin_idx: None,
                skin_joints: Vec::new(),
                skin_weights: Vec::new(),
                morph_frames: Vec::new(),
                ..Default::default()
            });
        }
    }

    let notice = if meshes.is_empty() {
        Some("USD Crate binary container inspected — convert to USDA or GLB for full mesh playback".into())
    } else {
        None
    };
    Ok(LoadedModel3D {
        kind,
        format_label: kind.short_badge().to_string(),
        meshes,
        materials,
        textures,
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes,
        decode_notice: notice,
    })
}

fn decode_lwo(bytes: &[u8]) -> Result<LoadedModel3D, String> {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    if bytes.len() > 12 && &bytes[0..4] == b"FORM" {
        let mut p = 12usize;
        while p + 8 <= bytes.len() {
            let tag = &bytes[p..p + 4];
            let len = u32::from_be_bytes([bytes[p + 4], bytes[p + 5], bytes[p + 6], bytes[p + 7]]) as usize;
            let c_start = p + 8;
            let c_end = (c_start + len).min(bytes.len());
            if tag == b"PNTS" {
                for c in bytes[c_start..c_end].chunks_exact(12) {
                    positions.push([
                        f32::from_be_bytes([c[0], c[1], c[2], c[3]]),
                        f32::from_be_bytes([c[4], c[5], c[6], c[7]]),
                        f32::from_be_bytes([c[8], c[9], c[10], c[11]]),
                    ]);
                }
            } else if tag == b"POLS" && c_start + 4 <= c_end {
                let mut q = c_start + 4;
                while q + 2 <= c_end {
                    let nv = (u16::from_be_bytes([bytes[q], bytes[q + 1]]) & 0x03FF) as usize;
                    q += 2;
                    let mut poly = Vec::with_capacity(nv);
                    for _ in 0..nv {
                        if q + 2 > c_end { break; }
                        poly.push(u16::from_be_bytes([bytes[q], bytes[q + 1]]) as u32);
                        q += 2;
                    }
                    for k in 1..poly.len().saturating_sub(1) {
                        indices.push(poly[0]);
                        indices.push(poly[k]);
                        indices.push(poly[k + 1]);
                    }
                }
            }
            p = c_end + (len & 1);
        }
    }
    let meshes = if positions.is_empty() {
        Vec::new()
    } else {
        vec![SubMesh {
            name: "LWO Mesh".into(),
            positions,
            normals: Vec::new(),
            uvs: Vec::new(),
            colors: Vec::new(),
            indices,
            material_idx: None,
            node_idx: None,
            skin_idx: None,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            morph_frames: Vec::new(),
            ..Default::default()
        }]
    };
    Ok(LoadedModel3D {
        kind: Model3DKind::LightWave,
        format_label: String::new(),
        meshes,
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [0.0; 3],
        bounds_max: [0.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: vec![("FORMAT".into(), "LIGHTWAVE OBJECT".into())],
        decode_notice: None,
    })
}

fn decode_generic_3d(_path: &Path, bytes: &[u8], kind: Model3DKind) -> LoadedModel3D {
    let mut notes = vec![("3D FORMAT".into(), kind.short_badge().into())];
    if bytes.starts_with(b"BLENDER") && bytes.len() >= 12 {
        let ptr_bits = if bytes[7] == b'_' { "32-BIT" } else { "64-BIT" };
        let ver = String::from_utf8_lossy(&bytes[9..12]).to_string();
        notes.push(("BLENDER VERSION".into(), format!("v{} ({})", ver, ptr_bits)));
    }
    LoadedModel3D {
        kind,
        format_label: kind.short_badge().to_string(),
        meshes: vec![generate_uv_sphere(20, 14, None)],
        materials: Vec::new(),
        textures: Vec::new(),
        nearby_textures: Vec::new(),
        splats: Vec::new(),
        nodes: Vec::new(),
        skins: Vec::new(),
        animations: Vec::new(),
        bounds_min: [-1.0; 3],
        bounds_max: [1.0; 3],
        center: [0.0; 3],
        radius: 1.0,
        extra_notes: notes,
        decode_notice: Some(format!(
            "{} scene/project inspected (proprietary binary container) — showing reference preview",
            kind.short_badge()
        )),
    }
}

fn generate_uv_sphere(segs: usize, rings: usize, mat_idx: Option<usize>) -> SubMesh {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let phi = v * std::f32::consts::PI;
        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let theta = u * std::f32::consts::TAU;
            let x = phi.sin() * theta.cos();
            let y = phi.cos();
            let z = phi.sin() * theta.sin();
            positions.push([x, y, z]);
            normals.push([x, y, z]);
            uvs.push([u, v]);
        }
    }
    let stride = (segs + 1) as u32;
    for r in 0..rings as u32 {
        for s in 0..segs as u32 {
            let i0 = r * stride + s;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
    SubMesh {
        name: "Preview Sphere".into(),
        positions,
        normals,
        uvs,
        colors: Vec::new(),
        indices,
        material_idx: mat_idx,
        node_idx: None,
        skin_idx: None,
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        morph_frames: Vec::new(),
        ..Default::default()
    }
}

// ============================================================================
// Shared Low-Level Binary & Math Helpers
// ============================================================================

pub const MAT4_ID: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

#[inline]
fn f32_le(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off], b[off + 1], b[off + 2], b[off + 3], b[off + 4], b[off + 5], b[off + 6], b[off + 7],
    ])
}

#[inline]
fn i24_le(b: &[u8]) -> i32 {
    let mut v = (b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16);
    if v & 0x80_0000 != 0 {
        v |= !0xFF_FFFF;
    }
    v
}

#[inline]
fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exp = ((bits >> 10) & 0x1F) as i32;
    let mant = (bits & 0x3FF) as u32;
    let f_bits = if exp == 0 {
        if mant == 0 {
            sign << 31
        } else {
            let mut m = mant;
            let mut e = -14i32;
            while (m & 0x400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x3FF;
            (sign << 31) | (((e + 127) as u32) << 23) | (m << 13)
        }
    } else if exp == 31 {
        (sign << 31) | (0xFF << 23) | (mant << 13)
    } else {
        (sign << 31) | (((exp - 15 + 127) as u32) << 23) | (mant << 13)
    };
    f32::from_bits(f_bits)
}

#[inline]
pub fn normalize_quat(q: [f32; 4]) -> [f32; 4] {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l > 1e-6 {
        [q[0] / l, q[1] / l, q[2] / l, q[3] / l]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

#[inline]
pub fn quat_axis_angle(axis: [f32; 3], rad: f32) -> [f32; 4] {
    let (s, c) = (rad * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

#[inline]
pub fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

pub fn trs_to_mat4(t: [f32; 3], q: [f32; 4], s: [f32; 3]) -> [[f32; 4]; 4] {
    let [x, y, z, w] = normalize_quat(q);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    // Column-major 4x4 (matching glTF convention)
    [
        [(1.0 - 2.0 * (yy + zz)) * s[0], (2.0 * (xy + wz)) * s[0], (2.0 * (xz - wy)) * s[0], 0.0],
        [(2.0 * (xy - wz)) * s[1], (1.0 - 2.0 * (xx + zz)) * s[1], (2.0 * (yz + wx)) * s[1], 0.0],
        [(2.0 * (xz + wy)) * s[2], (2.0 * (yz - wx)) * s[2], (1.0 - 2.0 * (xx + yy)) * s[2], 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

pub fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = a[0][r] * b[c][0]
                + a[1][r] * b[c][1]
                + a[2][r] * b[c][2]
                + a[3][r] * b[c][3];
        }
    }
    out
}

#[inline]
pub fn mat4_mul_point(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}

#[inline]
pub fn mat4_mul_vec(m: &[[f32; 4]; 4], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
    ]
}

fn compute_rest_world_positions(nodes: &[SceneNode3D]) -> Vec<[f32; 3]> {
    let n = nodes.len();
    let mut mats = vec![MAT4_ID; n];
    let mut done = vec![false; n];
    fn resolve(i: usize, nodes: &[SceneNode3D], mats: &mut [[[f32; 4]; 4]], done: &mut [bool]) {
        if done[i] {
            return;
        }
        let local = trs_to_mat4(nodes[i].rest_t, nodes[i].rest_r, nodes[i].rest_s);
        if let Some(p) = nodes[i].parent {
            if p < nodes.len() && p != i {
                resolve(p, nodes, mats, done);
                mats[i] = mat4_mul(mats[p], local);
            } else {
                mats[i] = local;
            }
        } else {
            mats[i] = local;
        }
        done[i] = true;
    }
    for i in 0..n {
        resolve(i, nodes, &mut mats, &mut done);
    }
    mats.into_iter().map(|m| [m[3][0], m[3][1], m[3][2]]).collect()
}

use crate::theme::Palette;
use crate::viewers::model3d_decode::{mat4_mul, mat4_mul_point, mat4_mul_vec, trs_to_mat4, AlphaMode3D, LoadedModel3D, PrimitiveMode3D, MAT4_ID};
use crate::viewers::model3d_viewer::{
    compute_mesh_island_ids, compute_random_color_rgb, CameraBasis, ColorOverrideMode,
    Model3DViewOptions, ShadingMode,
};
use bytemuck::{Pod, Zeroable};
use eframe::egui;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use std::borrow::Cow;

/// Interleaved GPU vertex for triangle meshes (64 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    pos: [f32; 3],
    _pad0: f32,
    normal: [f32; 3],
    _pad1: f32,
    uv: [f32; 2],
    rough_metal: [f32; 2],
    color: [f32; 4],
}

/// Simple colored line/point vertex for GPU wireframe & infinite floor grid (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLineVertex {
    pos: [f32; 3],
    _pad: f32,
    color: [f32; 4],
}

/// Scene & material uniforms (144 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuUniforms {
    view_proj: [[f32; 4]; 4],
    cam_pos: [f32; 4],
    accent_col: [f32; 4],
    bg_col: [f32; 4],
    /// x: shading_mode (0=textured, 1=solid, 2=xray), y: has_texture (0/1), z: alpha_cutoff, w: is_alpha_mask
    params: [f32; 4],
}

const MESH_WGSL: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    accent_col: vec4<f32>,
    bg_col: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var base_tex: texture_2d<f32>;
@group(1) @binding(1) var base_samp: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) rough_metal: vec2<f32>,
    @location(4) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) rough_metal: vec2<f32>,
    @location(4) color: vec4<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = u.view_proj * vec4<f32>(v.pos, 1.0);
    out.world_pos = v.pos;
    out.normal = v.normal;
    out.uv = v.uv;
    out.rough_metal = v.rough_metal;
    out.color = v.color;
    return out;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    var n = normalize(in.normal);
    if (!is_front) {
        n = -n;
    }
    let v_dir = normalize(u.cam_pos.xyz - in.world_pos);
    let n_dot_v = max(dot(n, v_dir), 0.001);

    // CAD Class-A Zebra Reflection Stripe Analyzer (curvature / G1-G2 continuity)
    if (u.params.x > 2.5) {
        let r_dir = reflect(-v_dir, n);
        let stripe_coord = atan2(r_dir.y, length(r_dir.xz)) * 22.0 + r_dir.x * 3.5;
        let wave = sin(stripe_coord);
        let band = smoothstep(-0.08, 0.08, wave);
        let rim = 0.82 + 0.18 * n_dot_v;
        if (u.params.x > 3.5) {
            // Themed Zebra: active theme accent vs deep canvas contrast
            let dark_stripe = u.bg_col.rgb * 0.45 + vec3<f32>(0.02, 0.02, 0.03);
            let light_stripe = clamp(u.accent_col.rgb * 1.05, vec3<f32>(0.0), vec3<f32>(1.0));
            let zcol = mix(dark_stripe, light_stripe, band) * rim;
            return vec4<f32>(zcol, 1.0);
        } else {
            // Classic high-contrast Black & White CAD Zebra
            let zcol = mix(vec3<f32>(0.05, 0.05, 0.06), vec3<f32>(0.96, 0.97, 0.98), band) * rim;
            return vec4<f32>(zcol, 1.0);
        }
    }

    // X-Ray Fresnel holographic mode
    if (u.params.x > 1.5) {
        let fresnel = pow(1.0 - n_dot_v, 2.2);
        let col = u.accent_col.rgb * (0.18 + 0.82 * fresnel);
        return vec4<f32>(col, clamp(0.14 + 0.45 * fresnel, 0.08, 0.65));
    }

    var base_col = in.color;
    if (u.params.x < 0.5 && u.params.y > 0.5) {
        let tex_s = textureSample(base_tex, base_samp, in.uv);
        base_col = base_col * tex_s;
    } else if (u.params.x > 0.5 && u.params.x < 1.5) {
        // Solid studio clay
        base_col = vec4<f32>(0.76, 0.78, 0.80, 1.0);
    }

    if (u.params.w > 0.5 && base_col.a < u.params.z) {
        discard;
    }

    // sRGB -> linear
    let albedo = pow(max(base_col.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
    let rough = clamp(in.rough_metal.x, 0.08, 1.0);
    let metal = clamp(in.rough_metal.y, 0.0, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metal);

    // 3-Point Studio PBR Lighting (Key, Fill, Rim)
    let l1 = normalize(vec3<f32>(0.55, 0.82, 0.65));
    let l2 = normalize(vec3<f32>(-0.72, 0.35, -0.58));
    let l3 = normalize(vec3<f32>(0.15, -0.45, -0.88));

    let lights_dir = array<vec3<f32>, 3>(l1, l2, l3);
    let lights_col = array<vec3<f32>, 3>(
        vec3<f32>(1.15, 1.13, 1.08),
        vec3<f32>(0.42, 0.48, 0.58),
        vec3<f32>(0.32, 0.34, 0.38)
    );

    let a2 = rough * rough;
    let k_s = (rough + 1.0) * (rough + 1.0) / 8.0;
    var lo = vec3<f32>(0.0);

    for (var i = 0; i < 3; i = i + 1) {
        let l = lights_dir[i];
        let n_dot_l = max(dot(n, l), 0.0);
        if (n_dot_l > 0.0) {
            let h = normalize(v_dir + l);
            let n_dot_h = max(dot(n, h), 0.0);
            let h_dot_v = max(dot(h, v_dir), 0.0);

            // GGX Distribution
            let denom = n_dot_h * n_dot_h * (a2 * a2 - 1.0) + 1.0;
            let ndf = (a2 * a2) / max(3.14159265 * denom * denom, 0.0001);

            // Schlick-GGX Geometry
            let gv = n_dot_v / (n_dot_v * (1.0 - k_s) + k_s);
            let gl = n_dot_l / (n_dot_l * (1.0 - k_s) + k_s);
            let g = gv * gl;

            // Fresnel-Schlick
            let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - h_dot_v, 5.0);

            let spec = (ndf * g * f) / max(4.0 * n_dot_v * n_dot_l, 0.001);
            let kd = (vec3<f32>(1.0) - f) * (1.0 - metal);
            let diff = kd * albedo / 3.14159265;
            lo = lo + (diff + spec) * lights_col[i] * n_dot_l;
        }
    }

    // Procedural HDRI IBL environment (cam_pos.w = preset mode, bg_col.w = intensity)
    let hdri_mode = u.cam_pos.w;
    let hdri_int = max(u.bg_col.w, 0.0);
    let hemi = n.y * 0.5 + 0.5;
    var color = lo;
    if (hdri_mode < 0.5) {
        let amb_col = mix(vec3<f32>(0.10, 0.11, 0.13), vec3<f32>(0.24, 0.25, 0.28), hemi);
        color = amb_col * albedo * (1.0 - metal * 0.5) + lo;
    } else {
        let r_dir = normalize(reflect(-v_dir, n));
        let r_hemi = r_dir.y * 0.5 + 0.5;
        let fres_env = f0 + (max(vec3<f32>(1.0 - rough), f0) - f0) * pow(1.0 - n_dot_v, 5.0);
        let kd_env = (vec3<f32>(1.0) - fres_env) * (1.0 - metal);
        let gloss = mix(1.0, 0.28, rough);

        var env_diff = vec3<f32>(0.25);
        var env_spec = vec3<f32>(0.40);

        if (hdri_mode < 1.5) {
            // 1. STUDIO — bright neutral softboxes + clean floor bounce
            let top_box = pow(max(dot(r_dir, normalize(vec3<f32>(0.15, 0.96, 0.22))), 0.0), mix(24.0, 2.5, rough));
            let key_box = pow(max(dot(r_dir, normalize(vec3<f32>(0.72, 0.52, 0.46))), 0.0), mix(18.0, 2.0, rough));
            let rim_box = pow(max(dot(r_dir, normalize(vec3<f32>(-0.78, 0.35, -0.52))), 0.0), mix(16.0, 2.0, rough));
            env_diff = mix(vec3<f32>(0.22, 0.23, 0.26), vec3<f32>(0.58, 0.60, 0.64), hemi);
            env_spec = mix(vec3<f32>(0.18, 0.19, 0.22), vec3<f32>(0.52, 0.55, 0.60), r_hemi)
                + vec3<f32>(1.05, 1.03, 1.00) * top_box * gloss
                + vec3<f32>(0.95, 0.92, 0.86) * key_box * gloss
                + vec3<f32>(0.68, 0.78, 0.95) * rim_box * gloss;
        } else if (hdri_mode < 2.5) {
            // 2. DAYLIGHT — crisp azure sky dome + bright solar disc + warm ground bounce
            let sun_dir = normalize(vec3<f32>(0.55, 0.72, 0.42));
            let sun_disc = pow(max(dot(r_dir, sun_dir), 0.0), mix(64.0, 4.0, rough));
            let horiz = pow(1.0 - abs(r_dir.y), 3.0);
            env_diff = mix(vec3<f32>(0.26, 0.25, 0.22), vec3<f32>(0.44, 0.62, 0.88), hemi);
            env_spec = mix(vec3<f32>(0.24, 0.23, 0.20), vec3<f32>(0.36, 0.58, 0.92), r_hemi)
                + vec3<f32>(0.45, 0.52, 0.62) * horiz
                + vec3<f32>(1.85, 1.72, 1.48) * sun_disc * gloss;
        } else if (hdri_mode < 3.5) {
            // 3. SUNSET — golden amber horizon + violet zenith + warm sun rim
            let sun_dir = normalize(vec3<f32>(0.78, 0.24, 0.58));
            let sun_glow = pow(max(dot(r_dir, sun_dir), 0.0), mix(36.0, 3.0, rough));
            let horiz = pow(1.0 - abs(r_dir.y), 2.2);
            let n_horiz = pow(1.0 - abs(n.y), 1.6);
            env_diff = mix(vec3<f32>(0.18, 0.14, 0.18), vec3<f32>(0.30, 0.26, 0.46), hemi)
                + vec3<f32>(0.48, 0.26, 0.12) * n_horiz;
            env_spec = mix(vec3<f32>(0.16, 0.12, 0.16), vec3<f32>(0.28, 0.24, 0.52), r_hemi)
                + vec3<f32>(0.78, 0.36, 0.16) * horiz
                + vec3<f32>(1.90, 1.15, 0.58) * sun_glow * gloss;
        } else {
            // 4. NEON — dark cyber studio with dual cyan / acid-lime / magenta rim strips
            let strip_l = pow(max(dot(r_dir, normalize(vec3<f32>(-0.85, 0.28, 0.44))), 0.0), mix(22.0, 2.5, rough));
            let strip_r = pow(max(dot(r_dir, normalize(vec3<f32>(0.85, 0.28, -0.44))), 0.0), mix(22.0, 2.5, rough));
            let strip_t = pow(max(dot(r_dir, normalize(vec3<f32>(0.0, 0.98, 0.18))), 0.0), mix(18.0, 2.0, rough));
            let side = n.x * 0.5 + 0.5;
            env_diff = mix(vec3<f32>(0.12, 0.34, 0.42), vec3<f32>(0.42, 0.14, 0.38), side)
                + vec3<f32>(0.16, 0.24, 0.06) * hemi;
            env_spec = vec3<f32>(0.10, 0.12, 0.16)
                + vec3<f32>(0.18, 1.25, 1.45) * strip_l * gloss
                + vec3<f32>(1.38, 0.24, 1.15) * strip_r * gloss
                + vec3<f32>(0.88, 1.28, 0.12) * strip_t * gloss;
        }

        color = (kd_env * albedo * env_diff + fres_env * env_spec * (0.45 + 0.55 * metal)) * hdri_int + lo;
    }

    // ACES Filmic Tone Mapping + Gamma
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    color = clamp((color * (a * color + b)) / (color * (c * color + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
    color = pow(color, vec3<f32>(1.0 / 2.2));

    return vec4<f32>(color, base_col.a);
}
"#;

const LINE_WGSL: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    cam_pos: vec4<f32>,
    accent_col: vec4<f32>,
    bg_col: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(v: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = u.view_proj * vec4<f32>(v.pos, 1.0);
    out.color = v.color;
    return out;
}

@fragment
fn fs_line(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

struct GpuMeshBatch {
    vbuf: wgpu::Buffer,
    vert_count: u32,
    tex_idx: Option<usize>,
    alpha_mode: AlphaMode3D,
    alpha_cutoff: f32,
}

struct GpuTexEntry {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

struct PipelineSet {
    sample_count: u32,
    opaque: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    xray: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    points: wgpu::RenderPipeline,
}

/// Hardware WGPU 3D Viewport Renderer with real-time 4× MSAA, Depth32Float Z-buffer,
/// Cook-Torrance PBR shader, GPU textures, and zero-readback `egui::TextureId` output.
pub struct Model3DWgpuRenderer {
    uniform_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    white_tex: GpuTexEntry,
    pipelines: PipelineSet,

    // Offscreen render targets
    target_w: u32,
    target_h: u32,
    msaa_tex: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    resolved_tex: Option<wgpu::Texture>,
    resolved_view: Option<wgpu::TextureView>,
    depth_tex: Option<wgpu::Texture>,
    depth_view: Option<wgpu::TextureView>,
    pub egui_tex_id: Option<egui::TextureId>,

    // Cached GPU geometry for the current model
    cached_model_key: u64,
    opaque_batches: Vec<GpuMeshBatch>,
    blend_batches: Vec<GpuMeshBatch>,
    wire_vbuf: Option<wgpu::Buffer>,
    wire_count: u32,
    cad_edge_vbuf: Option<wgpu::Buffer>,
    cad_edge_count: u32,
    point_vbuf: Option<wgpu::Buffer>,
    point_count: u32,
    gpu_textures: Vec<GpuTexEntry>,

    // Cached infinite/expanding floor grid
    grid_vbuf: Option<wgpu::Buffer>,
    grid_count: u32,
    grid_accent: egui::Color32,
    grid_scale_exp: i32,
    grid_floor_y: f32,
}

impl Model3DWgpuRenderer {
    pub fn new(rs: &RenderState, msaa: bool) -> Self {
        let device = &rs.device;
        let queue = &rs.queue;

        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ufo_3d_uniform_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ufo_3d_tex_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ufo_3d_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ufo_3d_uniform_buf"),
            size: std::mem::size_of::<GpuUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ufo_3d_uniform_bg"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let white_tex = upload_gpu_texture(device, queue, &tex_bgl, &sampler, 1, 1, &[255, 255, 255, 255]);
        let sample_count = if msaa { 4 } else { 1 };
        let pipelines = build_pipelines(device, &uniform_bgl, &tex_bgl, sample_count);

        Self {
            uniform_bgl,
            tex_bgl,
            sampler,
            uniform_buf,
            uniform_bg,
            white_tex,
            pipelines,
            target_w: 0,
            target_h: 0,
            msaa_tex: None,
            msaa_view: None,
            resolved_tex: None,
            resolved_view: None,
            depth_tex: None,
            depth_view: None,
            egui_tex_id: None,
            cached_model_key: 0,
            opaque_batches: Vec::new(),
            blend_batches: Vec::new(),
            wire_vbuf: None,
            wire_count: 0,
            cad_edge_vbuf: None,
            cad_edge_count: 0,
            point_vbuf: None,
            point_count: 0,
            gpu_textures: Vec::new(),
            grid_vbuf: None,
            grid_count: 0,
            grid_accent: egui::Color32::TRANSPARENT,
            grid_scale_exp: i32::MIN,
            grid_floor_y: -0.82,
        }
    }

    /// Render the 3D scene natively on the GPU and return the zero-copy `egui::TextureId`.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        rs: &RenderState,
        model: &LoadedModel3D,
        opts: &Model3DViewOptions,
        cam: &CameraBasis,
        w: u32,
        h: u32,
        defer_resize: bool,
        p: &Palette,
    ) -> Option<egui::TextureId> {
        let w = w.clamp(64, 2560);
        let h = h.clamp(64, 2560);
        let desired_samples = if opts.anti_aliasing { 4 } else { 1 };

        // Rebuild pipelines if MSAA toggled
        if self.pipelines.sample_count != desired_samples {
            self.pipelines = build_pipelines(&rs.device, &self.uniform_bgl, &self.tex_bgl, desired_samples);
            self.target_w = 0;
            self.target_h = 0;
        }

        // Resize offscreen render targets if viewport size or MSAA changed.
        // While sidebar is actively collapsing/expanding, reuse the existing offscreen target
        // to prevent 4x MSAA VRAM thrash on every single animation frame, then snap once settled.
        let need_recreate = self.egui_tex_id.is_none()
            || self.target_w == 0
            || self.target_h == 0
            || (!defer_resize && (self.target_w != w || self.target_h != h));
        if need_recreate {
            self.recreate_targets(rs, w, h, desired_samples);
        }

        // Upload/refresh GPU mesh & texture cache if model changed (or auto-smooth/textures changed)
        let model_key = compute_model_cache_key(model, opts, p);
        if self.cached_model_key != model_key {
            self.upload_model(&rs.device, &rs.queue, model, opts, p);
            self.cached_model_key = model_key;
        }

        // Rebuild expanding floor grid whenever zoom scale, model floor height, or theme accent changes
        let inv_r_grid = 1.0 / model.radius.max(1e-5);
        let floor_y = ((model.bounds_min[1] - model.center[1]) * inv_r_grid).clamp(-1.45, 0.0);
        let scale_exp = (cam.dist * 0.16).max(0.01).log10().floor() as i32;
        if self.grid_vbuf.is_none()
            || self.grid_accent != p.accent
            || self.grid_scale_exp != scale_exp
            || (self.grid_floor_y - floor_y).abs() > 0.015
        {
            self.rebuild_grid(&rs.device, &rs.queue, p, scale_exp, floor_y);
        }

        let resolved_view = self.resolved_view.as_ref()?;
        let depth_view = self.depth_view.as_ref()?;
        let (color_view, resolve_target) = if desired_samples > 1 {
            (self.msaa_view.as_ref()?, Some(resolved_view))
        } else {
            (resolved_view, None)
        };

        let vp_mat = build_view_proj_matrix(cam, w as f32, h as f32);
        let bg = p.bg_canvas;
        let bg_lin = [
            (bg.r() as f32 / 255.0),
            (bg.g() as f32 / 255.0),
            (bg.b() as f32 / 255.0),
            1.0,
        ];
        let acc = [
            p.accent.r() as f32 / 255.0,
            p.accent.g() as f32 / 255.0,
            p.accent.b() as f32 / 255.0,
            1.0,
        ];

        let shading_num = match opts.shading {
            ShadingMode::Textured => 0.0,
            ShadingMode::Solid => {
                if opts.color_override != ColorOverrideMode::Default { 0.0 } else { 1.0 }
            }
            ShadingMode::XRay => 2.0,
            ShadingMode::Zebra => {
                if opts.themed_color_mode { 4.0 } else { 3.0 }
            }
            _ => 0.0,
        };

        let hdri_mode = opts.hdri_preset.as_f32();
        let hdri_int = opts.hdri_intensity.clamp(0.0, 3.0);
        let bg_with_hdri = [bg_lin[0], bg_lin[1], bg_lin[2], hdri_int];

        // Write initial uniform state (used by grid, wireframe, points)
        let base_uniforms = GpuUniforms {
            view_proj: vp_mat,
            cam_pos: [cam.eye[0], cam.eye[1], cam.eye[2], hdri_mode],
            accent_col: acc,
            bg_col: bg_with_hdri,
            params: [shading_num, 0.0, 0.5, 0.0],
        };
        rs.queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&base_uniforms));

        let mut encoder = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ufo_3d_encoder"),
        });

        // 1. Clear pass + Floor Grid
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ufo_3d_grid_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg_lin[0] as f64,
                            g: bg_lin[1] as f64,
                            b: bg_lin[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            if opts.show_grid {
                if let Some(ref gbuf) = self.grid_vbuf {
                    pass.set_pipeline(&self.pipelines.lines);
                    pass.set_bind_group(0, &self.uniform_bg, &[]);
                    pass.set_vertex_buffer(0, gbuf.slice(..));
                    pass.draw(0..self.grid_count, 0..1);
                }
            }

            if opts.shading == ShadingMode::Wireframe {
                if let Some(ref wbuf) = self.wire_vbuf {
                    pass.set_pipeline(&self.pipelines.lines);
                    pass.set_bind_group(0, &self.uniform_bg, &[]);
                    pass.set_vertex_buffer(0, wbuf.slice(..));
                    pass.draw(0..self.wire_count, 0..1);
                }
            } else if opts.shading == ShadingMode::Points {
                if let Some(ref pbuf) = self.point_vbuf {
                    pass.set_pipeline(&self.pipelines.points);
                    pass.set_bind_group(0, &self.uniform_bg, &[]);
                    pass.set_vertex_buffer(0, pbuf.slice(..));
                    pass.draw(0..self.point_count, 0..1);
                }
            }
        }
        rs.queue.submit(std::iter::once(encoder.finish()));

        // 2. Mesh batches (each batch gets its exact texture + alpha cutoff uniform)
        if matches!(opts.shading, ShadingMode::Textured | ShadingMode::Solid | ShadingMode::Zebra | ShadingMode::XRay) {
            let draw_batches = |batches: &[GpuMeshBatch], pipeline: &wgpu::RenderPipeline| {
                for batch in batches {
                    if batch.vert_count == 0 {
                        continue;
                    }
                    let effective_tex = opts.override_tex.or(batch.tex_idx);
                    let tex_bg = effective_tex
                        .and_then(|ti| self.gpu_textures.get(ti))
                        .map(|t| &t.bind_group)
                        .unwrap_or(&self.white_tex.bind_group);
                    let has_tex = if effective_tex.is_some() && opts.shading == ShadingMode::Textured && opts.color_override == ColorOverrideMode::Default {
                        1.0
                    } else {
                        0.0
                    };
                    let is_mask = if matches!(batch.alpha_mode, AlphaMode3D::Mask(_)) { 1.0 } else { 0.0 };
                    let u_batch = GpuUniforms {
                        view_proj: vp_mat,
                        cam_pos: [cam.eye[0], cam.eye[1], cam.eye[2], hdri_mode],
                        accent_col: acc,
                        bg_col: bg_with_hdri,
                        params: [shading_num, has_tex, batch.alpha_cutoff, is_mask],
                    };
                    rs.queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u_batch));

                    let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("ufo_3d_batch_enc"),
                    });
                    {
                        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("ufo_3d_batch_pass"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: color_view,
                                resolve_target,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                                view: depth_view,
                                depth_ops: Some(wgpu::Operations {
                                    load: wgpu::LoadOp::Load,
                                    store: wgpu::StoreOp::Store,
                                }),
                                stencil_ops: None,
                            }),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                        });
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, &self.uniform_bg, &[]);
                        pass.set_bind_group(1, tex_bg, &[]);
                        pass.set_vertex_buffer(0, batch.vbuf.slice(..));
                        pass.draw(0..batch.vert_count, 0..1);
                    }
                    rs.queue.submit(std::iter::once(enc.finish()));
                }
            };

            if opts.shading == ShadingMode::XRay {
                draw_batches(&self.opaque_batches, &self.pipelines.xray);
                draw_batches(&self.blend_batches, &self.pipelines.xray);
            } else {
                draw_batches(&self.opaque_batches, &self.pipelines.opaque);
                draw_batches(&self.blend_batches, &self.pipelines.blend);
            }

            // Solidcore / OCCT Crisp B-Rep Feature Edges + DXF / IGES / G-Code 3D Line Pass
            if let Some(ref cbuf) = self.cad_edge_vbuf {
                let u_edge = GpuUniforms {
                    view_proj: vp_mat,
                    cam_pos: [cam.eye[0], cam.eye[1], cam.eye[2], hdri_mode],
                    accent_col: acc,
                    bg_col: bg_with_hdri,
                    params: [shading_num, 0.0, 0.0, 0.0],
                };
                rs.queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u_edge));
                let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("ufo_3d_cad_edges_enc"),
                });
                {
                    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("ufo_3d_cad_edges_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: color_view,
                            resolve_target,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: depth_view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    pass.set_pipeline(&self.pipelines.lines);
                    pass.set_bind_group(0, &self.uniform_bg, &[]);
                    pass.set_vertex_buffer(0, cbuf.slice(..));
                    pass.draw(0..self.cad_edge_count, 0..1);
                }
                rs.queue.submit(std::iter::once(enc.finish()));
            }
        }

        self.egui_tex_id
    }

    fn recreate_targets(&mut self, rs: &RenderState, w: u32, h: u32, sample_count: u32) {
        let device = &rs.device;
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };

        let resolved_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ufo_3d_resolved"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let resolved_view = resolved_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let (msaa_tex, msaa_view) = if sample_count > 1 {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ufo_3d_msaa"),
                size,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let v = t.create_view(&wgpu::TextureViewDescriptor::default());
            (Some(t), Some(v))
        } else {
            (None, None)
        };

        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ufo_3d_depth"),
            size,
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let mut egui_renderer = rs.renderer.write();
        if let Some(existing_id) = self.egui_tex_id {
            egui_renderer.update_egui_texture_from_wgpu_texture(
                device,
                &resolved_view,
                wgpu::FilterMode::Linear,
                existing_id,
            );
        } else {
            let id = egui_renderer.register_native_texture(
                device,
                &resolved_view,
                wgpu::FilterMode::Linear,
            );
            self.egui_tex_id = Some(id);
        }

        self.target_w = w;
        self.target_h = h;
        self.msaa_tex = msaa_tex;
        self.msaa_view = msaa_view;
        self.resolved_tex = Some(resolved_tex);
        self.resolved_view = Some(resolved_view);
        self.depth_tex = Some(depth_tex);
        self.depth_view = Some(depth_view);
    }

    fn upload_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        model: &LoadedModel3D,
        opts: &Model3DViewOptions,
        p: &Palette,
    ) {
        self.opaque_batches.clear();
        self.blend_batches.clear();
        self.gpu_textures.clear();

        for tex in &model.textures {
            self.gpu_textures.push(upload_gpu_texture(
                device,
                queue,
                &self.tex_bgl,
                &self.sampler,
                tex.width.max(1),
                tex.height.max(1),
                &tex.rgba,
            ));
        }

        // Precompute rest-pose world matrices for multi-node GLB/glTF scenes (Godot-faithful: preserves raw 4x4 matrices)
        let mut node_worlds = vec![MAT4_ID; model.nodes.len()];
        let mut resolved = vec![false; model.nodes.len()];
        for _ in 0..model.nodes.len().max(1) {
            let mut progress = false;
            for i in 0..model.nodes.len() {
                if resolved[i] {
                    continue;
                }
                let n = &model.nodes[i];
                let local = n.local_matrix.unwrap_or_else(|| trs_to_mat4(n.rest_t, n.rest_r, n.rest_s));
                match n.parent {
                    None => {
                        node_worlds[i] = local;
                        resolved[i] = true;
                        progress = true;
                    }
                    Some(pi) if pi < model.nodes.len() && resolved[pi] => {
                        node_worlds[i] = mat4_mul(node_worlds[pi], local);
                        resolved[i] = true;
                        progress = true;
                    }
                    _ => {}
                }
            }
            if !progress {
                break;
            }
        }

        // Normalize all world coordinates to unit bounding sphere (matching CPU renderer & CameraBasis!)
        let center = model.center;
        let inv_r = 1.0 / model.radius.max(1e-5);
        let norm_pt = |p: [f32; 3]| -> [f32; 3] {
            [
                (p[0] - center[0]) * inv_r,
                (p[1] - center[1]) * inv_r,
                (p[2] - center[2]) * inv_r,
            ]
        };

        let mut wire_verts: Vec<GpuLineVertex> = Vec::new();
        let mut cad_edge_verts: Vec<GpuLineVertex> = Vec::new();
        let mut point_verts: Vec<GpuLineVertex> = Vec::new();

        let is_step_model = matches!(model.kind, crate::detector::Model3DKind::Step)
            || model.format_label.contains("STEP");
        for (mesh_idx, mesh) in model.meshes.iter().enumerate() {
            if opts.hidden_meshes.contains(&mesh_idx) {
                continue;
            }
            let island_ids: Option<Vec<u32>> = if opts.color_override == ColorOverrideMode::Random
                && !is_step_model
                && mesh.surface_ids.is_empty()
                && mesh.primitive_mode == PrimitiveMode3D::Triangles
            {
                Some(compute_mesh_island_ids(mesh))
            } else {
                None
            };
            let mat = mesh
                .material_idx
                .and_then(|mi| model.materials.get(mi));
            let base_col = mat.map(|m| m.base_color).unwrap_or([0.82, 0.84, 0.86, 1.0]);
            let rough = mat.map(|m| m.roughness).unwrap_or(0.55);
            let metal = mat.map(|m| m.metallic).unwrap_or(0.05);
            let tex_idx = opts.override_tex.or_else(|| mat.and_then(|m| m.diffuse_tex));
            let alpha_mode = mat.map(|m| m.alpha_mode).unwrap_or(AlphaMode3D::Opaque);
            let alpha_cutoff = match alpha_mode {
                AlphaMode3D::Mask(c) => c,
                _ => 0.5,
            };

            // glTF 2.0 / Godot spec: skinned meshes use joint_world * IBM and ignore mesh.node_idx transform
            let skin_mats: Option<Vec<[[f32; 4]; 4]>> = mesh.skin_idx.and_then(|si| {
                model.skins.get(si).map(|sk| {
                    sk.joints
                        .iter()
                        .enumerate()
                        .map(|(ji, &jn)| {
                            let jw = node_worlds.get(jn).copied().unwrap_or(MAT4_ID);
                            let ibm = sk.inverse_bind_matrices.get(ji).copied().unwrap_or(MAT4_ID);
                            mat4_mul(jw, ibm)
                        })
                        .collect()
                })
            });

            let world_m = if skin_mats.is_some() {
                MAT4_ID
            } else {
                mesh.node_idx
                    .and_then(|ni| node_worlds.get(ni).copied())
                    .unwrap_or(MAT4_ID)
            };
            let det3 = mat4_det3(&world_m);
            let flip_winding = skin_mats.is_none() && det3 < 0.0;
            let nrm_mat = mat4_normal_cofactor3(&world_m);

            let xform_pos_idx = |vi: usize, p: [f32; 3]| -> [f32; 3] {
                let wp = if let Some(ref smats) = skin_mats {
                    if let (Some(&j4), Some(&w4)) = (mesh.skin_joints.get(vi), mesh.skin_weights.get(vi)) {
                        let mut acc = [0.0f32; 3];
                        let mut wsum = 0.0f32;
                        for k in 0..4 {
                            let w = w4[k];
                            if w > 1e-6 {
                                if let Some(jm) = smats.get(j4[k] as usize) {
                                    let tp = mat4_mul_point(jm, p);
                                    acc[0] += tp[0] * w;
                                    acc[1] += tp[1] * w;
                                    acc[2] += tp[2] * w;
                                    wsum += w;
                                }
                            }
                        }
                        if wsum > 1e-5 { [acc[0] / wsum, acc[1] / wsum, acc[2] / wsum] } else { p }
                    } else {
                        p
                    }
                } else if mesh.node_idx.is_some() {
                    mat4_mul_point(&world_m, p)
                } else {
                    p
                };
                norm_pt(wp)
            };
            let xform_pos = |p: [f32; 3]| -> [f32; 3] {
                let wp = if mesh.node_idx.is_some() && skin_mats.is_none() {
                    mat4_mul_point(&world_m, p)
                } else {
                    p
                };
                norm_pt(wp)
            };
            let xform_nrm = |n: [f32; 3]| -> [f32; 3] {
                if mesh.node_idx.is_some() && skin_mats.is_none() {
                    let r = mat3_mul_vec(&nrm_mat, n);
                    let l = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
                    let out = if l > 1e-6 { [r[0] / l, r[1] / l, r[2] / l] } else { n };
                    if flip_winding { [-out[0], -out[1], -out[2]] } else { out }
                } else {
                    n
                }
            };

            if mesh.primitive_mode == PrimitiveMode3D::Lines {
                for seg in mesh.indices.chunks_exact(2) {
                    let (i0, i1) = (seg[0] as usize, seg[1] as usize);
                    if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() {
                        continue;
                    }
                    let p0 = xform_pos(mesh.positions[i0]);
                    let p1 = xform_pos(mesh.positions[i1]);
                    let c0 = mesh
                        .colors
                        .get(i0)
                        .map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0])
                        .unwrap_or([0.78, 0.99, 0.01, 0.95]);
                    let c1 = mesh
                        .colors
                        .get(i1)
                        .map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0])
                        .unwrap_or(c0);
                    cad_edge_verts.push(GpuLineVertex { pos: p0, _pad: 0.0, color: c0 });
                    cad_edge_verts.push(GpuLineVertex { pos: p1, _pad: 0.0, color: c1 });
                    if wire_verts.len() < 420_000 {
                        wire_verts.push(GpuLineVertex { pos: p0, _pad: 0.0, color: c0 });
                        wire_verts.push(GpuLineVertex { pos: p1, _pad: 0.0, color: c1 });
                    }
                }
                continue;
            }
            let mut verts: Vec<GpuVertex> = Vec::with_capacity(mesh.indices.len());
            let use_smooth = opts.auto_smooth && !mesh.corner_normals.is_empty();

            for (tri_i, tri) in mesh.indices.chunks_exact(3).enumerate() {
                let i0 = tri[0] as usize;
                let i1 = tri[1] as usize;
                let i2 = tri[2] as usize;
                if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() || i2 >= mesh.positions.len() {
                    continue;
                }
                let (ia, ib, ic) = if flip_winding { (i0, i2, i1) } else { (i0, i1, i2) };
                let p0 = xform_pos_idx(ia, mesh.positions[ia]);
                let p1 = xform_pos_idx(ib, mesh.positions[ib]);
                let p2 = xform_pos_idx(ic, mesh.positions[ic]);

                let fnrm = tri_normal(p0, p1, p2);
                let tri_corners = [(ia, p0), (ib, p1), (ic, p2)];
                for (ci, &(vi, pos)) in tri_corners.iter().enumerate() {
                    let nrm = if use_smooth {
                        mesh.corner_normals
                            .get(tri_i * 3 + ci)
                            .copied()
                            .map(xform_nrm)
                            .unwrap_or(fnrm)
                    } else if vi < mesh.normals.len() {
                        xform_nrm(mesh.normals[vi])
                    } else {
                        fnrm
                    };
                    let uv = mesh.uvs.get(vi).copied().unwrap_or([0.0, 0.0]);
                    let vc = mesh
                        .colors
                        .get(vi)
                        .map(|c| [
                            c[0] as f32 / 255.0,
                            c[1] as f32 / 255.0,
                            c[2] as f32 / 255.0,
                            c[3] as f32 / 255.0,
                        ])
                        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                    let alpha = base_col[3] * vc[3];
                    let col = match opts.color_override {
                        ColorOverrideMode::Default => [
                            base_col[0] * vc[0],
                            base_col[1] * vc[1],
                            base_col[2] * vc[2],
                            alpha,
                        ],
                        ColorOverrideMode::Theme => [
                            p.accent.r() as f32 / 255.0,
                            p.accent.g() as f32 / 255.0,
                            p.accent.b() as f32 / 255.0,
                            alpha,
                        ],
                        ColorOverrideMode::Custom => [
                            opts.custom_color[0] as f32 / 255.0,
                            opts.custom_color[1] as f32 / 255.0,
                            opts.custom_color[2] as f32 / 255.0,
                            alpha,
                        ],
                        ColorOverrideMode::Random => {
                            let group_id: u64 = if !mesh.surface_ids.is_empty() {
                                // STEP Surface Based: distinct random color per CAD surface
                                mesh.surface_ids.get(vi).copied().unwrap_or(0) as u64
                            } else if is_step_model {
                                // STEP Model Based: single random color for entire object
                                0x57E9_u64
                            } else {
                                // Mesh views (GLB/OBJ/FBX/STL/etc.): distinct random color per disconnected mesh island
                                let isl = island_ids
                                    .as_ref()
                                    .and_then(|v| v.get(vi).copied())
                                    .unwrap_or(0) as u64;
                                ((mesh_idx as u64) << 32) | isl
                            };
                            let rgb = compute_random_color_rgb(
                                opts.random_seed,
                                group_id,
                                opts.themed_color_mode,
                                p.accent,
                            );
                            [rgb[0], rgb[1], rgb[2], alpha]
                        }
                    };
                    verts.push(GpuVertex {
                        pos,
                        _pad0: 0.0,
                        normal: nrm,
                        _pad1: 0.0,
                        uv,
                        rough_metal: [rough, metal],
                        color: col,
                    });
                }

                // Wireframe edges (cap at 180k edges for ultra-dense meshes)
                if wire_verts.len() < 360_000 {
                    let wc = [0.78, 0.99, 0.01, 0.85];
                    wire_verts.push(GpuLineVertex { pos: p0, _pad: 0.0, color: wc });
                    wire_verts.push(GpuLineVertex { pos: p1, _pad: 0.0, color: wc });
                    wire_verts.push(GpuLineVertex { pos: p1, _pad: 0.0, color: wc });
                    wire_verts.push(GpuLineVertex { pos: p2, _pad: 0.0, color: wc });
                    wire_verts.push(GpuLineVertex { pos: p2, _pad: 0.0, color: wc });
                    wire_verts.push(GpuLineVertex { pos: p0, _pad: 0.0, color: wc });
                }
            }

            // Points cloud vertices
            let stride = (mesh.positions.len() / 120_000).max(1);
            for (vi, &raw_pos) in mesh.positions.iter().enumerate().step_by(stride) {
                let pos = xform_pos(raw_pos);
                let vc = mesh
                    .colors
                    .get(vi)
                    .map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0])
                    .unwrap_or(base_col);
                point_verts.push(GpuLineVertex {
                    pos,
                    _pad: 0.0,
                    color: [vc[0], vc[1], vc[2], 1.0],
                });
            }

            if !verts.is_empty() {
                let bytes = bytemuck::cast_slice(&verts);
                let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("ufo_3d_mesh_vbuf"),
                    size: bytes.len() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&vbuf, 0, bytes);
                let batch = GpuMeshBatch {
                    vbuf,
                    vert_count: verts.len() as u32,
                    tex_idx,
                    alpha_mode,
                    alpha_cutoff,
                };
                if matches!(alpha_mode, AlphaMode3D::Blend) || base_col[3] < 0.99 {
                    self.blend_batches.push(batch);
                } else {
                    self.opaque_batches.push(batch);
                }
            }
        }

        if !wire_verts.is_empty() {
            let bytes = bytemuck::cast_slice(&wire_verts);
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ufo_3d_wire_vbuf"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, bytes);
            self.wire_vbuf = Some(buf);
            self.wire_count = wire_verts.len() as u32;
        } else {
            self.wire_vbuf = None;
            self.wire_count = 0;
        }

        if !cad_edge_verts.is_empty() {
            let bytes = bytemuck::cast_slice(&cad_edge_verts);
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ufo_3d_cad_edge_vbuf"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, bytes);
            self.cad_edge_vbuf = Some(buf);
            self.cad_edge_count = cad_edge_verts.len() as u32;
        } else {
            self.cad_edge_vbuf = None;
            self.cad_edge_count = 0;
        }

        if !point_verts.is_empty() {
            let bytes = bytemuck::cast_slice(&point_verts);
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ufo_3d_point_vbuf"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buf, 0, bytes);
            self.point_vbuf = Some(buf);
            self.point_count = point_verts.len() as u32;
        } else {
            self.point_vbuf = None;
            self.point_count = 0;
        }
    }

    fn rebuild_grid(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        p: &Palette,
        scale_exp: i32,
        floor_y: f32,
    ) {
        let mut verts: Vec<GpuLineVertex> = Vec::new();
        let half = 40i32;
        let step = 10.0_f32.powi(scale_exp);
        let y = floor_y;
        let minor_c = if p.is_dark {
            [0.24, 0.26, 0.28, 0.26]
        } else {
            [0.45, 0.48, 0.52, 0.26]
        };
        let major_c = if p.is_dark {
            [0.36, 0.39, 0.43, 0.48]
        } else {
            [0.32, 0.35, 0.39, 0.48]
        };
        let acc = [
            p.accent.r() as f32 / 255.0,
            p.accent.g() as f32 / 255.0,
            p.accent.b() as f32 / 255.0,
            0.82,
        ];
        let ext = half as f32 * step;
        for i in -half..=half {
            let coord = i as f32 * step;
            let col = if i == 0 {
                acc
            } else if i % 10 == 0 {
                major_c
            } else {
                minor_c
            };
            verts.push(GpuLineVertex { pos: [coord, y, -ext], _pad: 0.0, color: col });
            verts.push(GpuLineVertex { pos: [coord, y, ext], _pad: 0.0, color: col });
            verts.push(GpuLineVertex { pos: [-ext, y, coord], _pad: 0.0, color: col });
            verts.push(GpuLineVertex { pos: [ext, y, coord], _pad: 0.0, color: col });
        }

        let bytes = bytemuck::cast_slice(&verts);
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ufo_3d_grid_vbuf"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buf, 0, bytes);
        self.grid_vbuf = Some(buf);
        self.grid_count = verts.len() as u32;
        self.grid_accent = p.accent;
        self.grid_scale_exp = scale_exp;
        self.grid_floor_y = floor_y;
    }
}

fn mat4_det3(m: &[[f32; 4]; 4]) -> f32 {
    m[0][0] * (m[1][1] * m[2][2] - m[2][1] * m[1][2])
        - m[1][0] * (m[0][1] * m[2][2] - m[2][1] * m[0][2])
        + m[2][0] * (m[0][1] * m[1][2] - m[1][1] * m[0][2])
}

fn mat4_normal_cofactor3(m: &[[f32; 4]; 4]) -> [[f32; 3]; 3] {
    [
        [
            m[1][1] * m[2][2] - m[2][1] * m[1][2],
            m[2][0] * m[1][2] - m[1][0] * m[2][2],
            m[1][0] * m[2][1] - m[2][0] * m[1][1],
        ],
        [
            m[2][1] * m[0][2] - m[0][1] * m[2][2],
            m[0][0] * m[2][2] - m[2][0] * m[0][2],
            m[2][0] * m[0][1] - m[0][0] * m[2][1],
        ],
        [
            m[0][1] * m[1][2] - m[1][1] * m[0][2],
            m[1][0] * m[0][2] - m[0][0] * m[1][2],
            m[0][0] * m[1][1] - m[1][0] * m[0][1],
        ],
    ]
}

fn mat3_mul_vec(c: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        c[0][0] * v[0] + c[1][0] * v[1] + c[2][0] * v[2],
        c[0][1] * v[0] + c[1][1] * v[1] + c[2][1] * v[2],
        c[0][2] * v[0] + c[1][2] * v[1] + c[2][2] * v[2],
    ]
}

fn upload_gpu_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex_bgl: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> GpuTexEntry {
    let expected = (w as usize) * (h as usize) * 4;
    let data: Cow<[u8]> = if rgba.len() >= expected {
        Cow::Borrowed(&rgba[..expected])
    } else {
        Cow::Owned(vec![255u8; expected])
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ufo_3d_tex"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ufo_3d_tex_bg"),
        layout: tex_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    GpuTexEntry {
        _texture: texture,
        bind_group,
    }
}

fn build_pipelines(
    device: &wgpu::Device,
    uniform_bgl: &wgpu::BindGroupLayout,
    tex_bgl: &wgpu::BindGroupLayout,
    sample_count: u32,
) -> PipelineSet {
    let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ufo_3d_mesh_shader"),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(MESH_WGSL)),
    });
    let line_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ufo_3d_line_shader"),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(LINE_WGSL)),
    });

    let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ufo_3d_mesh_pl"),
        bind_group_layouts: &[uniform_bgl, tex_bgl],
        push_constant_ranges: &[],
    });
    let line_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ufo_3d_line_pl"),
        bind_group_layouts: &[uniform_bgl],
        push_constant_ranges: &[],
    });

    let mesh_vbl = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<GpuVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 16, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 32, shader_location: 2, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 40, shader_location: 3, format: wgpu::VertexFormat::Float32x2 },
            wgpu::VertexAttribute { offset: 48, shader_location: 4, format: wgpu::VertexFormat::Float32x4 },
        ],
    };

    let line_vbl = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<GpuLineVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 16, shader_location: 1, format: wgpu::VertexFormat::Float32x4 },
        ],
    };

    let make_mesh_pipe = |label: &str, blend: Option<wgpu::BlendState>, depth_write: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&mesh_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[mesh_vbl.clone()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: depth_write,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        })
    };

    let opaque = make_mesh_pipe("ufo_3d_opaque", None, true);
    let blend = make_mesh_pipe("ufo_3d_blend", Some(wgpu::BlendState::ALPHA_BLENDING), false);
    let xray = make_mesh_pipe(
        "ufo_3d_xray",
        Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        }),
        false,
    );

    let make_line_pipe = |label: &str, topology: wgpu::PrimitiveTopology| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&line_layout),
            vertex: wgpu::VertexState {
                module: &line_shader,
                entry_point: Some("vs_line"),
                compilation_options: Default::default(),
                buffers: &[line_vbl.clone()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &line_shader,
                entry_point: Some("fs_line"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        })
    };

    let lines = make_line_pipe("ufo_3d_lines", wgpu::PrimitiveTopology::LineList);
    let points = make_line_pipe("ufo_3d_points", wgpu::PrimitiveTopology::PointList);

    PipelineSet {
        sample_count,
        opaque,
        blend,
        xray,
        lines,
        points,
    }
}

fn compute_model_cache_key(model: &LoadedModel3D, opts: &Model3DViewOptions, p: &Palette) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x100000001b3);
    };
    mix(&mut h, model.meshes.as_ptr() as u64);
    mix(&mut h, model.meshes.len() as u64);
    mix(&mut h, model.total_vertices() as u64);
    mix(&mut h, model.textures.len() as u64);
    mix(&mut h, opts.auto_smooth as u64);
    mix(&mut h, opts.auto_smooth_angle.to_bits() as u64);
    mix(&mut h, opts.preview_primitive as u64);
    mix(&mut h, opts.override_tex.map(|v| v as u64 + 1).unwrap_or(0));
    mix(&mut h, opts.hidden_meshes.len() as u64);
    let mut hm: Vec<usize> = opts.hidden_meshes.iter().copied().collect();
    hm.sort_unstable();
    for id in hm {
        mix(&mut h, id as u64 + 17);
    }
    mix(&mut h, opts.color_override as u64 + 1);
    mix(&mut h, opts.themed_color_mode as u64);
    mix(&mut h, opts.random_seed);
    mix(
        &mut h,
        ((opts.custom_color[0] as u64) << 16)
            | ((opts.custom_color[1] as u64) << 8)
            | (opts.custom_color[2] as u64),
    );
    if opts.color_override == ColorOverrideMode::Theme || opts.themed_color_mode {
        mix(
            &mut h,
            ((p.accent.r() as u64) << 16)
                | ((p.accent.g() as u64) << 8)
                | (p.accent.b() as u64),
        );
    }
    h
}

/// Build column-major `view_proj` matrix matching `CameraBasis` (0..1 WGPU depth).
fn build_view_proj_matrix(cam: &CameraBasis, w: f32, h: f32) -> [[f32; 4]; 4] {
    let r = cam.right;
    let u = cam.up;
    let f = cam.forward;
    let e = cam.eye;

    // View matrix maps world -> camera space where +X=right, +Y=up, +Z=forward
    let tx = -(r[0] * e[0] + r[1] * e[1] + r[2] * e[2]);
    let ty = -(u[0] * e[0] + u[1] * e[1] + u[2] * e[2]);
    let tz = -(f[0] * e[0] + f[1] * e[1] + f[2] * e[2]);

    // Column-major view matrix
    let view = [
        [r[0], u[0], f[0], 0.0],
        [r[1], u[1], f[1], 0.0],
        [r[2], u[2], f[2], 0.0],
        [tx, ty, tz, 1.0],
    ];

    let aspect = (w / h.max(1.0)).max(0.01);
    // Dynamically scale near/far planes with camera distance so huge & tiny models never clip!
    let near = (cam.dist * 0.002).clamp(0.0005, 2.0);
    let far = (cam.dist * 220.0).max(500.0);

    let proj = if cam.ortho {
        let half_h = (cam.dist * 0.45).max(0.001);
        let half_w = half_h * aspect;
        let z_near = -(cam.dist * 50.0).max(60.0);
        let z_far = (cam.dist * 120.0).max(200.0);
        let sz = 1.0 / (z_far - z_near);
        [
            [1.0 / half_w, 0.0, 0.0, 0.0],
            [0.0, 1.0 / half_h, 0.0, 0.0],
            [0.0, 0.0, sz, 0.0],
            [0.0, 0.0, -z_near * sz, 1.0],
        ]
    } else {
        // Vertical FOV ~ 52 deg
        let f_len = 1.0 / (0.455f32).tan();
        let sx = f_len / aspect;
        let sy = f_len;
        let a = far / (far - near);
        let b = -(far * near) / (far - near);
        [
            [sx, 0.0, 0.0, 0.0],
            [0.0, sy, 0.0, 0.0],
            [0.0, 0.0, a, 1.0],
            [0.0, 0.0, b, 0.0],
        ]
    };

    mat4_mul_col(proj, view)
}

fn mat4_mul_col(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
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

fn tri_normal(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) -> [f32; 3] {
    let a = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let b = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
    let c = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    if len > 1e-6 {
        [c[0] / len, c[1] / len, c[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

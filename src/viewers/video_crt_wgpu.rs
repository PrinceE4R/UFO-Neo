use crate::theme::Palette;
use crate::viewers::video_viewer::{CrtConfig, CrtMode};
use bytemuck::{Pod, Zeroable};
use eframe::egui;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use std::borrow::Cow;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CrtUniforms {
    /// x: width, y: height, z: mode (1=ThemedCrt, 2=PhosphorColor, 3=Cctv), w: curvature
    dims_mode_curv: [f32; 4],
    /// x: bloom, y: scanlines, z: chroma, w: vignette
    fx_params: [f32; 4],
    /// x: flicker_phase, y: scanline_phase, z: animated_scanlines (0/1), w: edge_glow (0/1)
    anim_flags: [f32; 4],
    /// Primary accent RGBA (0..1)
    accent_col: [f32; 4],
    /// Canvas background RGBA (0..1)
    canvas_col: [f32; 4],
}

const CRT_WGSL: &str = r#"
struct Uniforms {
    dims_mode_curv: vec4<f32>,
    fx_params: vec4<f32>,
    anim_flags: vec4<f32>,
    accent_col: vec4<f32>,
    canvas_col: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var out: VsOut;
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(x, y);
    return out;
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let w = max(u.dims_mode_curv.x, 1.0);
    let h = max(u.dims_mode_curv.y, 1.0);
    let mode = u.dims_mode_curv.z;
    let curv = u.dims_mode_curv.w;
    let bloom = u.fx_params.x;
    let scan_depth = u.fx_params.y;
    let chroma = u.fx_params.z;
    let vig_amt = u.fx_params.w;
    let flicker_phase = u.anim_flags.x;
    let scan_phase = u.anim_flags.y;
    let anim_scan = u.anim_flags.z;
    let edge_glow = u.anim_flags.w;

    // 1. Barrel distortion UV warp
    let centered = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
    let r2 = dot(centered, centered);
    let warp_k = select(curv * 0.18, curv * 0.08, mode > 2.5);
    let warped = centered * (1.0 + warp_k * r2);
    let uv = warped * 0.5 + vec2<f32>(0.5, 0.5);

    // Out-of-bezel mask: transparent alpha so ANY canvas theme color blends seamlessly!
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        if (edge_glow > 0.5 && mode < 2.5) {
            let d = max(abs(warped.x) - 1.0, abs(warped.y) - 1.0);
            let glow = clamp(exp(-d * 18.0) * 0.28, 0.0, 1.0);
            return vec4<f32>(u.accent_col.rgb * glow, glow);
        }
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    // 2. Chromatic aberration sampling
    let ca_shift = chroma * (0.002 + 0.008 * r2);
    let dir = centered * ca_shift;
    let r_s = textureSampleLevel(src_tex, src_samp, clamp(uv + dir, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r;
    let g_s = textureSampleLevel(src_tex, src_samp, uv, 0.0).g;
    let b_s = textureSampleLevel(src_tex, src_samp, clamp(uv - dir, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).b;
    let base_rgb = vec3<f32>(r_s, g_s, b_s);

    // Fast 4-tap phosphor bloom halo
    let px = vec2<f32>(2.5 / w, 2.5 / h);
    let blur = (
        textureSampleLevel(src_tex, src_samp, clamp(uv + vec2<f32>(px.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb +
        textureSampleLevel(src_tex, src_samp, clamp(uv - vec2<f32>(px.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb +
        textureSampleLevel(src_tex, src_samp, clamp(uv + vec2<f32>(0.0, px.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb +
        textureSampleLevel(src_tex, src_samp, clamp(uv - vec2<f32>(0.0, px.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb
    ) * 0.25;

    let luma = dot(base_rgb, vec3<f32>(0.299, 0.587, 0.114));
    let blur_luma = dot(blur, vec3<f32>(0.299, 0.587, 0.114));

    // 3. Scanlines + optional rolling cathode wave
    let py = uv.y * h;
    let scan_wave = sin(py * 3.14159265) * 0.5 + 0.5;
    var scan_mul = 1.0 - scan_depth * 0.42 * (1.0 - scan_wave);
    if (anim_scan > 0.5) {
        let roll_y = fract(uv.y - scan_phase * 0.35);
        let roll_bar = exp(-pow((roll_y - 0.5) * 14.0, 2.0)) * 0.16;
        scan_mul += roll_bar;
    }

    // Subtle tube flicker + vignette
    let flicker = 1.0 + sin(flicker_phase * 37.0) * 0.015;
    let vig = clamp(1.0 - r2 * vig_amt * 0.46, 0.12, 1.0);

    var col: vec3<f32>;
    if (mode > 2.5) {
        // CCTV Surveillance mode: high-contrast desaturated night-cam grade + interlacing + animated grain
        let contrast_luma = clamp((luma - 0.45) * 1.28 + 0.48, 0.0, 1.0);
        let grain = (hash12(floor(uv * vec2<f32>(w * 0.5, h * 0.5)) + vec2<f32>(fract(flicker_phase * 13.7) * 97.0, fract(scan_phase * 7.3) * 53.0)) - 0.5) * 0.12;
        let interlace = select(1.0, 0.88, (u32(py) & 1u) == 1u);
        let cam_l = clamp(contrast_luma + grain + blur_luma * bloom * 0.15, 0.0, 1.0);
        let tint = vec3<f32>(0.86, 1.0, 0.90);
        col = mix(base_rgb * 0.25, vec3<f32>(cam_l) * tint, 0.85) * interlace;
    } else if (mode < 1.5) {
        // Alien CRT Terminal: map luminance into Canvas -> Primary phosphor gradient + hot core
        let boosted = clamp(luma + blur_luma * bloom * 0.45, 0.0, 1.25);
        let grad = mix(u.canvas_col.rgb, u.accent_col.rgb, clamp(boosted, 0.0, 1.0));
        let hot_core = max(boosted - 0.78, 0.0) * 0.85;
        col = grad + vec3<f32>(hot_core);
    } else {
        // Phosphor Color CRT: preserve movie colors + RGB fringing + Primary bloom halo
        let halo = u.accent_col.rgb * (blur_luma * bloom * 0.22);
        col = base_rgb + blur * (bloom * 0.28) + halo;
    }

    col = col * scan_mul * vig * flicker;
    // Soft inner bezel fade to transparent alpha (premultiplied) for seamless canvas blending
    let edge_d = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    let bezel_fade = smoothstep(0.0, 0.015, edge_d);
    let clamped = clamp(col, vec3<f32>(0.0), vec3<f32>(1.0));

    return vec4<f32>(clamped * bezel_fade, bezel_fade);
}
"#;

pub struct VideoCrtWgpuRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    src_tex: Option<wgpu::Texture>,
    dst_tex: Option<wgpu::Texture>,
    dst_view: Option<wgpu::TextureView>,
    dst_egui_id: Option<egui::TextureId>,
    bind_group: Option<wgpu::BindGroup>,
    width: u32,
    height: u32,
}

impl VideoCrtWgpuRenderer {
    pub fn new(rs: &RenderState) -> Self {
        let device = &rs.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ufo_video_crt_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(CRT_WGSL)),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ufo_video_crt_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ufo_video_crt_pl"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ufo_video_crt_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ufo_video_crt_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ufo_video_crt_uniforms"),
            size: std::mem::size_of::<CrtUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            bind_group_layout,
            sampler,
            uniform_buf,
            src_tex: None,
            dst_tex: None,
            dst_view: None,
            dst_egui_id: None,
            bind_group: None,
            width: 0,
            height: 0,
        }
    }

    fn ensure_textures(&mut self, rs: &RenderState, width: u32, height: u32) {
        if self.width == width && self.height == height && self.src_tex.is_some() && self.dst_egui_id.is_some() {
            return;
        }
        let device = &rs.device;
        let extent = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };

        let src_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ufo_video_crt_src"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let src_view = src_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let dst_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ufo_video_crt_dst"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let dst_view = dst_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ufo_video_crt_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut egui_renderer = rs.renderer.write();
        if let Some(id) = self.dst_egui_id {
            egui_renderer.update_egui_texture_from_wgpu_texture(
                device,
                &dst_view,
                wgpu::FilterMode::Linear,
                id,
            );
        } else {
            let id = egui_renderer.register_native_texture(
                device,
                &dst_view,
                wgpu::FilterMode::Linear,
            );
            self.dst_egui_id = Some(id);
        }

        self.src_tex = Some(src_tex);
        self.dst_tex = Some(dst_tex);
        self.dst_view = Some(dst_view);
        self.bind_group = Some(bind_group);
        self.width = width;
        self.height = height;
    }

    pub fn render(
        &mut self,
        rs: &RenderState,
        upload_rgba: Option<&[u8]>,
        width: u32,
        height: u32,
        cfg: &CrtConfig,
        flicker_phase: f32,
        scanline_phase: f32,
        p: &Palette,
    ) -> Option<egui::TextureId> {
        if width == 0 || height == 0 {
            return None;
        }
        self.ensure_textures(rs, width, height);

        if let (Some(rgba), Some(ref src_tex)) = (upload_rgba, &self.src_tex) {
            if rgba.len() >= (width as usize) * (height as usize) * 4 {
                rs.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: src_tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &rgba[..(width as usize) * (height as usize) * 4],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: Some(height),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }

        let mode_f = match cfg.mode {
            CrtMode::Off => 0.0,
            CrtMode::ThemedCrt => 1.0,
            CrtMode::PhosphorColor => 2.0,
            CrtMode::Cctv => 3.0,
        };
        let uniforms = CrtUniforms {
            dims_mode_curv: [width as f32, height as f32, mode_f, cfg.curvature],
            fx_params: [cfg.bloom, cfg.scanlines, cfg.chroma, cfg.vignette],
            anim_flags: [
                flicker_phase,
                scanline_phase,
                if cfg.animated_scanlines { 1.0 } else { 0.0 },
                if cfg.edge_glow { 1.0 } else { 0.0 },
            ],
            accent_col: [
                p.accent.r() as f32 / 255.0,
                p.accent.g() as f32 / 255.0,
                p.accent.b() as f32 / 255.0,
                1.0,
            ],
            canvas_col: [
                p.bg_canvas.r() as f32 / 255.0,
                p.bg_canvas.g() as f32 / 255.0,
                p.bg_canvas.b() as f32 / 255.0,
                1.0,
            ],
        };
        rs.queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let dst_view = self.dst_view.as_ref()?;
        let bind_group = self.bind_group.as_ref()?;
        let mut encoder = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("ufo_video_crt_enc"),
        });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ufo_video_crt_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&self.pipeline);
            rpass.set_bind_group(0, bind_group, &[]);
            rpass.draw(0..3, 0..1);
        }
        rs.queue.submit(Some(encoder.finish()));

        self.dst_egui_id
    }
}

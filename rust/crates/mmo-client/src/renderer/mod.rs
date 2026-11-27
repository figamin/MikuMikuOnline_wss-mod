use crate::embedded::{SHADOW_TGA, TOON_TEXTURES};
use crate::world::WorldState;
use bytemuck::{Pod, Zeroable};
use egui_wgpu::ScreenDescriptor;
use glam::{Mat4, Vec3};
use mmo_assets::ModelData;
use std::collections::HashMap;
use std::sync::Arc;
use wgpu::util::DeviceExt;
use winit::window::Window;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    edge_scale: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadowVertex {
    pos: [f32; 3],
    uv: [f32; 2],
    alpha: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ToonUniforms {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    light_dir: [f32; 4],
    light_diffuse: [f32; 4],
    light_ambient: [f32; 4],
    camera_pos: [f32; 4],
    mat_diffuse: [f32; 4],
    mat_ambient: [f32; 4],
    mat_specular: [f32; 4],
    edge_color: [f32; 4],
    params: [f32; 4], // edge_size, has_tex, has_toon, is_outline
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadowUniforms {
    view_proj: [[f32; 4]; 4],
}

struct GpuMesh {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    model_ptr: *const ModelData,
}

pub struct MmoRenderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,

    toon_pipeline_opaque: wgpu::RenderPipeline,
    toon_pipeline_alpha: wgpu::RenderPipeline,
    toon_pipeline_outline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,

    uniform_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,

    white_tex_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    toon_views: Vec<wgpu::TextureView>,
    shadow_bg: wgpu::BindGroup,

    static_meshes: HashMap<String, GpuMesh>,
    tex_cache: HashMap<String, wgpu::TextureView>,

    pub egui_renderer: egui_wgpu::Renderer,
}

impl MmoRenderer {
    pub async fn new(window: Arc<Window>, width: u32, height: u32) -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let surface = instance.create_surface(window)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .ok_or_else(|| anyhow::anyhow!("No compatible GPU adapter found"))?;

        #[cfg(target_arch = "wasm32")]
        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
        #[cfg(not(target_arch = "wasm32"))]
        let limits = adapter.limits();

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("mmo_device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: limits,
                    memory_hints: Default::default(),
                },
                None,
            )
            .await?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes[0]
        };

        let usage = if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        };

        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let depth_view = create_depth_view(&device, config.width, config.height);

        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("toon_u_bgl"),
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
            label: Some("toon_tex_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow_tex_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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

        let toon_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("toon_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/toon.wgsl").into()),
        });
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shadow_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/shadow.wgsl").into()),
        });

        let toon_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("toon_pl_layout"),
            bind_group_layouts: &[&uniform_bgl, &tex_bgl],
            push_constant_ranges: &[],
        });

        let toon_vlayout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 2 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 32, shader_location: 3 },
            ],
        };

        let toon_pipeline_opaque = make_toon_pipeline(
            &device, &toon_layout, &toon_shader, &toon_vlayout, format, None, None, true,
        );
        let toon_pipeline_alpha = make_toon_pipeline(
            &device,
            &toon_layout,
            &toon_shader,
            &toon_vlayout,
            format,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            None,
            false,
        );
        let toon_pipeline_outline = make_toon_pipeline(
            &device,
            &toon_layout,
            &toon_shader,
            &toon_vlayout,
            format,
            Some(wgpu::BlendState::ALPHA_BLENDING),
            Some(wgpu::Face::Front),
            true,
        );

        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow_pl_layout"),
            bind_group_layouts: &[&uniform_bgl, &shadow_bgl],
            push_constant_ranges: &[],
        });
        let shadow_vlayout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ShadowVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 12, shader_location: 1 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 20, shader_location: 2 },
            ],
        };
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow_pl"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs_main"),
                buffers: &[shadow_vlayout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shadow_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let white_tex_view = upload_rgba_texture(&device, &queue, 1, 1, &[255, 255, 255, 255], "white");
        let mut toon_views = Vec::with_capacity(TOON_TEXTURES.len());
        for (i, bytes) in TOON_TEXTURES.iter().enumerate() {
            let v = upload_image_bytes(&device, &queue, bytes, &format!("toon_{}", i))
                .unwrap_or_else(|| upload_rgba_texture(&device, &queue, 1, 1, &[255, 255, 255, 255], "toon_fb"));
            toon_views.push(v);
        }
        let shadow_view = upload_image_bytes(&device, &queue, SHADOW_TGA, "shadow")
            .unwrap_or_else(|| upload_rgba_texture(&device, &queue, 1, 1, &[0, 0, 0, 128], "shadow_fb"));
        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow_bg"),
            layout: &shadow_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&shadow_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });

        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            format,
            Some(wgpu::TextureFormat::Depth32Float),
            1,
            false,
        );

        Ok(Self {
            device,
            queue,
            surface,
            config,
            depth_view,
            toon_pipeline_opaque,
            toon_pipeline_alpha,
            toon_pipeline_outline,
            shadow_pipeline,
            uniform_bgl,
            tex_bgl,
            white_tex_view,
            sampler,
            toon_views,
            shadow_bg,
            static_meshes: HashMap::new(),
            tex_cache: HashMap::new(),
            egui_renderer,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth_view = create_depth_view(&self.device, width, height);
    }

    pub fn render_frame(
        &mut self,
        render_world: bool,
        world: &WorldState,
        warp_positions: &[[f32; 3]],
        my_id: u32,
        my_channel: u8,
        edge_size: f32,
        egui_ctx: &egui::Context,
        full_output: egui::FullOutput,
        screenshot_path: Option<&str>,
    ) -> anyhow::Result<Option<Vec<u8>>> {
        for (id, delta) in &full_output.textures_delta.set {
            self.egui_renderer
                .update_texture(&self.device, &self.queue, *id, delta);
        }

        let output_tex = match self.surface.get_current_texture() {
            Ok(t) => t,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        let view = output_tex
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("mmo_frame_encoder"),
            });

        // Prepare draw calls if in 3D world
        let mut prepared_draws: Vec<DrawBatch> = Vec::new();
        let mut shadow_verts: Vec<ShadowVertex> = Vec::new();
        let mut shadow_ubuf: Option<wgpu::Buffer> = None;

        if render_world {
            let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
            let vp = world.camera.view_proj_lh(aspect);

            // Stage static mesh
            self.ensure_static_mesh("stage", &world.stage_model);
            self.ensure_model_textures(&world.stage_model);
            let stage_xf = Mat4::from_scale(Vec3::splat(world.map_scale));
            prepared_draws.push(self.build_static_batch("stage", &world.stage_model, stage_xf, vp, world, 0.0));

            // Skydome
            self.ensure_static_mesh("skydome", &world.skydome_model);
            self.ensure_model_textures(&world.skydome_model);
            let sky_xf = Mat4::from_translation(Vec3::new(world.camera.current_target.x, 800.0, world.camera.current_target.z))
                * Mat4::from_rotation_y(world.skydome_rot_y)
                * Mat4::from_scale(Vec3::splat(world.skydome_scale));
            prepared_draws.push(self.build_static_batch("skydome", &world.skydome_model, sky_xf, vp, world, 0.0));

            // Warp objects
            if !warp_positions.is_empty() {
                self.ensure_static_mesh("warpobj", &world.warp_model);
                self.ensure_model_textures(&world.warp_model);
                for &wp in warp_positions {
                    let wp_xf = Mat4::from_translation(Vec3::from_array(wp))
                        * Mat4::from_scale(Vec3::splat(world.warp_scale));
                    prepared_draws.push(self.build_static_batch("warpobj", &world.warp_model, wp_xf, vp, world, 0.0));
                }
            }

            // Local player (CPU skinned)
            let (local_m, local_skinned) =
                world.skinned_vertices_for(&world.local.model_name, &world.local.motion_player);
            self.ensure_model_textures(&local_m);
            let local_xf = Mat4::from_translation(world.local.pos)
                * Mat4::from_rotation_y(world.local.roty);
            prepared_draws.push(self.build_dynamic_batch(
                &local_m,
                &local_skinned,
                local_xf,
                vp,
                world,
                edge_size,
            ));
            collect_shadow_polys(
                world,
                world.local.pos,
                world.local.model_height,
                world.local.shadow_size,
                &mut shadow_verts,
            );

            // Remote players
            for (&uid, rem) in &world.remotes {
                let Some(rec) = world.players.get(&uid) else {
                    continue;
                };
                if !rec.login || rec.channel != my_channel || uid == my_id {
                    continue;
                }
                let (rm, rskinned) = world.skinned_vertices_for(&rec.model_name, &rem.motion_player);
                self.ensure_model_textures(&rm);
                let rxf = Mat4::from_translation(rem.pos) * Mat4::from_rotation_y(rem.roty);
                prepared_draws.push(self.build_dynamic_batch(
                    &rm,
                    &rskinned,
                    rxf,
                    vp,
                    world,
                    edge_size,
                ));
                collect_shadow_polys(world, rem.pos, rem.model_height, rem.shadow_size, &mut shadow_verts);
            }

            if !shadow_verts.is_empty() {
                let su = ShadowUniforms {
                    view_proj: vp.to_cols_array_2d(),
                };
                shadow_ubuf = Some(self.device.create_buffer_init(
                    &wgpu::util::BufferInitDescriptor {
                        label: Some("shadow_ubuf"),
                        contents: bytemuck::bytes_of(&su),
                        usage: wgpu::BufferUsages::UNIFORM,
                    },
                ));
            }
        }

        let shadow_vbuf = if !shadow_verts.is_empty() {
            Some(
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("shadow_vbuf"),
                        contents: bytemuck::cast_slice(&shadow_verts),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
            )
        } else {
            None
        };
        let shadow_ubg = shadow_ubuf.as_ref().map(|ub| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow_ubg"),
                layout: &self.uniform_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ub.as_entire_binding(),
                }],
            })
        });

        let paint_jobs = egui_ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
        let screen_desc = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: full_output.pixels_per_point,
        };
        let extra_cmds = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &paint_jobs,
            &screen_desc,
        );

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mmo_main_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.08,
                            g: 0.12,
                            b: 0.18,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            if render_world {
                // Pass 1: Opaque meshes
                rpass.set_pipeline(&self.toon_pipeline_opaque);
                for batch in &prepared_draws {
                    rpass.set_vertex_buffer(0, batch.vbuf.slice(..));
                    rpass.set_index_buffer(batch.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    for dc in &batch.opaque_calls {
                        rpass.set_bind_group(0, &dc.u_bg, &[]);
                        rpass.set_bind_group(1, &dc.tex_bg, &[]);
                        rpass.draw_indexed(dc.offset..dc.offset + dc.count, 0, 0..1);
                    }
                }

                // Pass 2: Outlines
                rpass.set_pipeline(&self.toon_pipeline_outline);
                for batch in &prepared_draws {
                    if batch.outline_calls.is_empty() {
                        continue;
                    }
                    rpass.set_vertex_buffer(0, batch.vbuf.slice(..));
                    rpass.set_index_buffer(batch.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    for dc in &batch.outline_calls {
                        rpass.set_bind_group(0, &dc.u_bg, &[]);
                        rpass.set_bind_group(1, &dc.tex_bg, &[]);
                        rpass.draw_indexed(dc.offset..dc.offset + dc.count, 0, 0..1);
                    }
                }

                // Pass 3: Projected shadows
                if let (Some(svb), Some(subg)) = (&shadow_vbuf, &shadow_ubg) {
                    rpass.set_pipeline(&self.shadow_pipeline);
                    rpass.set_bind_group(0, subg, &[]);
                    rpass.set_bind_group(1, &self.shadow_bg, &[]);
                    rpass.set_vertex_buffer(0, svb.slice(..));
                    rpass.draw(0..shadow_verts.len() as u32, 0..1);
                }

                // Pass 4: Semi-transparent meshes
                rpass.set_pipeline(&self.toon_pipeline_alpha);
                for batch in &prepared_draws {
                    if batch.alpha_calls.is_empty() {
                        continue;
                    }
                    rpass.set_vertex_buffer(0, batch.vbuf.slice(..));
                    rpass.set_index_buffer(batch.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    for dc in &batch.alpha_calls {
                        rpass.set_bind_group(0, &dc.u_bg, &[]);
                        rpass.set_bind_group(1, &dc.tex_bg, &[]);
                        rpass.draw_indexed(dc.offset..dc.offset + dc.count, 0, 0..1);
                    }
                }
            }

            // Pass 5: egui UI overlay
            self.egui_renderer
                .render(&mut rpass.forget_lifetime(), &paint_jobs, &screen_desc);
        }

        let png_bytes_out = None;
        let capture_staging = if screenshot_path.is_some()
            && self.config.usage.contains(wgpu::TextureUsages::COPY_SRC)
        {
            let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let unpadded = self.config.width * 4;
            let padded = unpadded.div_ceil(align) * align;
            let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("screenshot_buf"),
                size: (padded * self.config.height) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &output_tex.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded),
                        rows_per_image: Some(self.config.height),
                    },
                },
                wgpu::Extent3d {
                    width: self.config.width,
                    height: self.config.height,
                    depth_or_array_layers: 1,
                },
            );
            Some((staging, padded))
        } else {
            None
        };

        let mut cmds = extra_cmds;
        cmds.push(encoder.finish());
        self.queue.submit(cmds);

        #[cfg(not(target_arch = "wasm32"))]
        if let (Some((staging, padded)), Some(path)) = (capture_staging, screenshot_path) {
            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            self.device.poll(wgpu::Maintain::Wait);
            if rx.recv().ok().is_some_and(|r| r.is_ok()) {
                let data = slice.get_mapped_range();
                let mut rgba = Vec::with_capacity((self.config.width * self.config.height * 4) as usize);
                let is_bgra = matches!(
                    self.config.format,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
                );
                for y in 0..self.config.height {
                    let row = &data[(y * padded) as usize..(y * padded + self.config.width * 4) as usize];
                    for px in row.chunks_exact(4) {
                        if is_bgra {
                            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                        } else {
                            rgba.extend_from_slice(px);
                        }
                    }
                }
                if let Some(img) = image::RgbaImage::from_raw(self.config.width, self.config.height, rgba) {
                    let _ = img.save(path);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (&capture_staging, screenshot_path);

        output_tex.present();

        for id in &full_output.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }

        Ok(png_bytes_out)
    }

    fn ensure_static_mesh(&mut self, key: &str, model: &Arc<ModelData>) {
        let ptr = Arc::as_ptr(model);
        if let Some(existing) = self.static_meshes.get(key) {
            if existing.model_ptr == ptr {
                return;
            }
        }
        let verts: Vec<GpuVertex> = model
            .vertices
            .iter()
            .map(|v| GpuVertex {
                pos: v.pos.to_array(),
                normal: v.normal.to_array(),
                uv: v.uv.to_array(),
                edge_scale: v.edge_scale,
            })
            .collect();
        let vbuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(key),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let ibuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(key),
                contents: bytemuck::cast_slice(&model.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        self.static_meshes.insert(
            key.to_string(),
            GpuMesh {
                vbuf,
                ibuf,
                model_ptr: ptr,
            },
        );
    }

    fn ensure_model_textures(&mut self, model: &ModelData) {
        for (name, bytes) in &model.embedded_textures {
            if !self.tex_cache.contains_key(name) {
                if let Some(view) = upload_image_bytes(&self.device, &self.queue, bytes, name) {
                    self.tex_cache.insert(name.clone(), view);
                }
            }
        }
    }

    fn build_static_batch(
        &self,
        key: &str,
        model: &ModelData,
        model_xf: Mat4,
        vp: Mat4,
        world: &WorldState,
        edge_size: f32,
    ) -> DrawBatch {
        let mesh = &self.static_meshes[key];
        let mut batch = DrawBatch {
            vbuf: mesh.vbuf.clone(),
            ibuf: mesh.ibuf.clone(),
            opaque_calls: Vec::new(),
            alpha_calls: Vec::new(),
            outline_calls: Vec::new(),
        };
        self.populate_material_calls(model, model_xf, vp, world, edge_size, &mut batch);
        batch
    }

    fn build_dynamic_batch(
        &self,
        model: &ModelData,
        skinned: &[(Vec3, Vec3)],
        model_xf: Mat4,
        vp: Mat4,
        world: &WorldState,
        edge_size: f32,
    ) -> DrawBatch {
        let verts: Vec<GpuVertex> = model
            .vertices
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let (p, n) = skinned.get(i).copied().unwrap_or((v.pos, v.normal));
                GpuVertex {
                    pos: p.to_array(),
                    normal: n.to_array(),
                    uv: v.uv.to_array(),
                    edge_scale: v.edge_scale,
                }
            })
            .collect();
        let vbuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dyn_vbuf"),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let ibuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dyn_ibuf"),
                contents: bytemuck::cast_slice(&model.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let mut batch = DrawBatch {
            vbuf,
            ibuf,
            opaque_calls: Vec::new(),
            alpha_calls: Vec::new(),
            outline_calls: Vec::new(),
        };
        self.populate_material_calls(model, model_xf, vp, world, edge_size, &mut batch);
        batch
    }

    fn populate_material_calls(
        &self,
        model: &ModelData,
        model_xf: Mat4,
        vp: Mat4,
        world: &WorldState,
        edge_size: f32,
        batch: &mut DrawBatch,
    ) {
        for mat in &model.materials {
            if mat.index_count == 0 {
                continue;
            }
            let tex_view = mat
                .texture
                .as_ref()
                .and_then(|t| self.tex_cache.get(t))
                .unwrap_or(&self.white_tex_view);
            let has_tex = if mat.texture.as_ref().is_some_and(|t| self.tex_cache.contains_key(t)) {
                1.0
            } else {
                0.0
            };
            let toon_view = if let Some(tt) = &mat.toon_texture {
                self.tex_cache.get(tt).unwrap_or(&self.toon_views[0])
            } else if (mat.toon_index as usize) < self.toon_views.len() {
                &self.toon_views[mat.toon_index as usize]
            } else {
                &self.toon_views[0]
            };

            let tex_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mat_tex_bg"),
                layout: &self.tex_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(tex_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(toon_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });

            let u = ToonUniforms {
                view_proj: vp.to_cols_array_2d(),
                model: model_xf.to_cols_array_2d(),
                light_dir: world.light.direction.extend(0.0).to_array(),
                light_diffuse: world.light.diffuse.extend(1.0).to_array(),
                light_ambient: world.light.ambient.extend(1.0).to_array(),
                camera_pos: world.camera.current_pos.extend(1.0).to_array(),
                mat_diffuse: mat.diffuse.to_array(),
                mat_ambient: mat.ambient.extend(1.0).to_array(),
                mat_specular: mat.specular.extend(mat.shininess).to_array(),
                edge_color: mat.edge_color.to_array(),
                params: [mat.edge_size * edge_size * 0.03, has_tex, if model.is_character { 1.0 } else { 0.0 }, 0.0],
            };
            let ubuf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mat_u"),
                    contents: bytemuck::bytes_of(&u),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let u_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mat_ubg"),
                layout: &self.uniform_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                }],
            });

            let call = DrawCall {
                offset: mat.index_offset,
                count: mat.index_count,
                u_bg,
                tex_bg: tex_bg.clone(),
            };
            if mat.semi_transparent {
                batch.alpha_calls.push(call);
            } else {
                batch.opaque_calls.push(call);
            }

            if mat.draw_edge && edge_size > 0.0 && mat.edge_size > 0.0 && model.is_character {
                let mut uo = u;
                uo.params[3] = 1.0;
                let uobuf = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("mat_uo"),
                        contents: bytemuck::bytes_of(&uo),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let uo_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mat_uobg"),
                    layout: &self.uniform_bgl,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uobuf.as_entire_binding(),
                    }],
                });
                batch.outline_calls.push(DrawCall {
                    offset: mat.index_offset,
                    count: mat.index_count,
                    u_bg: uo_bg,
                    tex_bg,
                });
            }
        }
    }
}

struct DrawCall {
    offset: u32,
    count: u32,
    u_bg: wgpu::BindGroup,
    tex_bg: wgpu::BindGroup,
}

struct DrawBatch {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    opaque_calls: Vec<DrawCall>,
    alpha_calls: Vec<DrawCall>,
    outline_calls: Vec<DrawCall>,
}

fn collect_shadow_polys(
    world: &WorldState,
    pos: Vec3,
    model_height: f32,
    shadow_size: f32,
    out: &mut Vec<ShadowVertex>,
) {
    let sh = model_height * world.map_scale;
    let ss = shadow_size * world.map_scale;
    let hits = world.collider.capsule_query(
        pos + Vec3::new(0.0, 0.5 * sh, 0.0),
        pos + Vec3::new(0.0, -sh, 0.0),
        ss,
    );
    for hit in hits {
        let slide = hit.normal * 0.5;
        for vp in hit.positions {
            let p = vp + slide;
            let alpha = if vp.y > pos.y - sh {
                0.5 * (1.0 - (vp.y - pos.y).abs() / sh).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let u = (vp.x - pos.x) / (ss * 2.0) + 0.5;
            let v = (vp.z - pos.z) / (ss * 2.0) + 0.5;
            out.push(ShadowVertex {
                pos: p.to_array(),
                uv: [u, v],
                alpha,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn make_toon_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    vlayout: &wgpu::VertexBufferLayout<'_>,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
    cull_mode: Option<wgpu::Face>,
    depth_write: bool,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("toon_pl"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[vlayout.clone()],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Cw,
            cull_mode,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: depth_write,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn create_depth_view(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth_tex"),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

fn upload_image_bytes(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bytes: &[u8],
    label: &str,
) -> Option<wgpu::TextureView> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    Some(upload_rgba_texture(
        device,
        queue,
        rgba.width(),
        rgba.height(),
        rgba.as_raw(),
        label,
    ))
}

fn upload_rgba_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    rgba: &[u8],
    label: &str,
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: w.max(1),
        height: h.max(1),
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        size,
    );
    tex.create_view(&wgpu::TextureViewDescriptor::default())
}

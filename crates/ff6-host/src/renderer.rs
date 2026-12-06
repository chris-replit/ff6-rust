//! Real `wgpu` 22 renderer for the 256×224 SNES framebuffer (aspect-preserved nearest-neighbor)
//! plus `egui` 0.29 clipped-primitive + texture-delta overlay rendering.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use ff6_ppu::{SCREEN_HEIGHT, SCREEN_WIDTH};
use winit::window::Window;

const FB_SHADER: &str = r#"
struct Uniforms {
    scale_x: f32,
    scale_y: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0) var fb_tex: texture_2d<f32>;
@group(0) @binding(1) var fb_samp: sampler;
@group(0) @binding(2) var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var pts = array<vec2<f32>, 6>(
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>( 1.0, -1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    var out: VsOut;
    let p = pts[idx];
    out.pos = vec4<f32>(p.x * u.scale_x, p.y * u.scale_y, 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(fb_tex, fb_samp, in.uv);
}
"#;

const EGUI_SHADER: &str = r#"
struct ScreenUniform {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> screen: ScreenUniform;
@group(1) @binding(0) var egui_tex: texture_2d<f32>;
@group(1) @binding(1) var egui_samp: sampler;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    let x = 2.0 * in.pos.x / screen.screen_size.x - 1.0;
    let y = 1.0 - 2.0 * in.pos.y / screen.screen_size.y;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSample(egui_tex, egui_samp, in.uv);
    return in.color * tex;
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct EguiGpuVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

fn block_on_simple<F: Future>(fut: F) -> F::Output {
    fn dummy_raw_waker() -> RawWaker {
        fn no_op(_: *const ()) {}
        fn clone(_: *const ()) -> RawWaker {
            dummy_raw_waker()
        }
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, no_op, no_op, no_op);
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    let waker = unsafe { Waker::from_raw(dummy_raw_waker()) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = Box::pin(fut);
    loop {
        match Pin::as_mut(&mut fut).poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

struct EguiTextureEntry {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

pub struct WgpuRenderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    fb_texture: wgpu::Texture,
    fb_uniform: wgpu::Buffer,
    fb_bind_group: wgpu::BindGroup,
    fb_pipeline: wgpu::RenderPipeline,
    egui_pipeline: wgpu::RenderPipeline,
    egui_screen_uniform: wgpu::Buffer,
    egui_screen_bind_group: wgpu::BindGroup,
    egui_tex_layout: wgpu::BindGroupLayout,
    egui_sampler: wgpu::Sampler,
    egui_textures: HashMap<egui::TextureId, EguiTextureEntry>,
}

impl WgpuRenderer {
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("wgpu create_surface failed: {e}"))?;

        let adapter = block_on_simple(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| "No suitable wgpu adapter found".to_string())?;

        let (device, queue) = block_on_simple(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("ff6-host-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| format!("wgpu request_device failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        // 256x224 RGBA framebuffer texture
        let fb_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ff6-framebuffer"),
            size: wgpu::Extent3d {
                width: SCREEN_WIDTH as u32,
                height: SCREEN_HEIGHT as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let fb_view = fb_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let fb_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ff6-fb-nearest"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let fb_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ff6-fb-uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let fb_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ff6-fb-layout"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let fb_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ff6-fb-bg"),
            layout: &fb_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&fb_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&fb_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: fb_uniform.as_entire_binding(),
                },
            ],
        });

        let fb_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ff6-fb-shader"),
            source: wgpu::ShaderSource::Wgsl(FB_SHADER.into()),
        });
        let fb_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ff6-fb-pl"),
            bind_group_layouts: &[&fb_layout],
            push_constant_ranges: &[],
        });
        let fb_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ff6-fb-pipeline"),
            layout: Some(&fb_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &fb_shader,
                entry_point: "vs_main",
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &fb_shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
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

        // egui overlay pipeline
        let egui_screen_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ff6-egui-screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let egui_screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ff6-egui-screen-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let egui_screen_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ff6-egui-screen-bg"),
            layout: &egui_screen_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: egui_screen_uniform.as_entire_binding(),
            }],
        });
        let egui_tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ff6-egui-tex-layout"),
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
        let egui_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ff6-egui-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let egui_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ff6-egui-shader"),
            source: wgpu::ShaderSource::Wgsl(EGUI_SHADER.into()),
        });
        let egui_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ff6-egui-pl"),
            bind_group_layouts: &[&egui_screen_layout, &egui_tex_layout],
            push_constant_ranges: &[],
        });
        let egui_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ff6-egui-pipeline"),
            layout: Some(&egui_pl),
            vertex: wgpu::VertexState {
                module: &egui_shader,
                entry_point: "vs_main",
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<EguiGpuVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            offset: 0,
                            shader_location: 0,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                        wgpu::VertexAttribute {
                            offset: 8,
                            shader_location: 1,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                        wgpu::VertexAttribute {
                            offset: 16,
                            shader_location: 2,
                            format: wgpu::VertexFormat::Float32x4,
                        },
                    ],
                }],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &egui_shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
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

        let renderer = Self {
            surface,
            device,
            queue,
            config,
            fb_texture,
            fb_uniform,
            fb_bind_group,
            fb_pipeline,
            egui_pipeline,
            egui_screen_uniform,
            egui_screen_bind_group,
            egui_tex_layout,
            egui_sampler,
            egui_textures: HashMap::new(),
        };
        renderer.update_aspect_uniform();
        Ok(renderer)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.update_aspect_uniform();
    }

    fn update_aspect_uniform(&self) {
        let win_aspect = self.config.width as f32 / self.config.height.max(1) as f32;
        let snes_aspect = SCREEN_WIDTH as f32 / SCREEN_HEIGHT as f32;
        let (sx, sy) = if win_aspect >= snes_aspect {
            (snes_aspect / win_aspect, 1.0f32)
        } else {
            (1.0f32, win_aspect / snes_aspect)
        };
        let mut bytes = [0u8; 16];
        bytes[0..4].copy_from_slice(&sx.to_le_bytes());
        bytes[4..8].copy_from_slice(&sy.to_le_bytes());
        self.queue.write_buffer(&self.fb_uniform, 0, &bytes);
    }

    fn apply_egui_textures(&mut self, delta: &egui::TexturesDelta) {
        for (id, img_delta) in &delta.set {
            let (w, h, rgba): (u32, u32, Vec<u8>) = match &img_delta.image {
                egui::ImageData::Color(c) => (
                    c.width() as u32,
                    c.height() as u32,
                    c.pixels.iter().flat_map(|p| p.to_array()).collect(),
                ),
                egui::ImageData::Font(f) => (
                    f.width() as u32,
                    f.height() as u32,
                    f.srgba_pixels(None).flat_map(|p| p.to_array()).collect(),
                ),
            };
            if let Some([x, y]) = img_delta.pos {
                if let Some(entry) = self.egui_textures.get(id) {
                    self.queue.write_texture(
                        wgpu::ImageCopyTexture {
                            texture: &entry.texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: x as u32,
                                y: y as u32,
                                z: 0,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &rgba,
                        wgpu::ImageDataLayout {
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
                }
            } else {
                let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("ff6-egui-tex"),
                    size: wgpu::Extent3d {
                        width: w.max(1),
                        height: h.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                self.queue.write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &rgba,
                    wgpu::ImageDataLayout {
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
                let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ff6-egui-tex-bg"),
                    layout: &self.egui_tex_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.egui_sampler),
                        },
                    ],
                });
                self.egui_textures
                    .insert(*id, EguiTextureEntry { texture, bind_group });
            }
        }
        for id in &delta.free {
            self.egui_textures.remove(id);
        }
    }

    pub fn render(
        &mut self,
        framebuffer_rgba: &[u8],
        egui_primitives: &[egui::ClippedPrimitive],
        egui_textures: &egui::TexturesDelta,
        pixels_per_point: f32,
    ) -> Result<(), wgpu::SurfaceError> {
        self.apply_egui_textures(egui_textures);

        // Upload 256x224 RGBA framebuffer into GPU texture
        self.queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &self.fb_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            framebuffer_rgba,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some((SCREEN_WIDTH * 4) as u32),
                rows_per_image: Some(SCREEN_HEIGHT as u32),
            },
            wgpu::Extent3d {
                width: SCREEN_WIDTH as u32,
                height: SCREEN_HEIGHT as u32,
                depth_or_array_layers: 1,
            },
        );

        let screen_w_pts = self.config.width as f32 / pixels_per_point;
        let screen_h_pts = self.config.height as f32 / pixels_per_point;
        let mut screen_bytes = [0u8; 16];
        screen_bytes[0..4].copy_from_slice(&screen_w_pts.to_le_bytes());
        screen_bytes[4..8].copy_from_slice(&screen_h_pts.to_le_bytes());
        self.queue
            .write_buffer(&self.egui_screen_uniform, 0, &screen_bytes);

        // Pre-build egui vertex/index GPU buffers for this frame
        struct DrawMesh {
            vb: wgpu::Buffer,
            ib: wgpu::Buffer,
            idx_count: u32,
            tex_id: egui::TextureId,
            scissor: [u32; 4],
        }
        let mut egui_draws: Vec<DrawMesh> = Vec::new();
        for prim in egui_primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &prim.primitive else {
                continue;
            };
            if mesh.vertices.is_empty() || mesh.indices.is_empty() {
                continue;
            }
            if !self.egui_textures.contains_key(&mesh.texture_id) {
                continue;
            }
            let x0 = (prim.clip_rect.min.x * pixels_per_point)
                .round()
                .clamp(0.0, self.config.width as f32) as u32;
            let y0 = (prim.clip_rect.min.y * pixels_per_point)
                .round()
                .clamp(0.0, self.config.height as f32) as u32;
            let x1 = (prim.clip_rect.max.x * pixels_per_point)
                .round()
                .clamp(0.0, self.config.width as f32) as u32;
            let y1 = (prim.clip_rect.max.y * pixels_per_point)
                .round()
                .clamp(0.0, self.config.height as f32) as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }

            let mut vbytes = Vec::with_capacity(mesh.vertices.len() * std::mem::size_of::<EguiGpuVertex>());
            for v in &mesh.vertices {
                let c = v.color.to_array();
                let gv = EguiGpuVertex {
                    pos: [v.pos.x, v.pos.y],
                    uv: [v.uv.x, v.uv.y],
                    color: [
                        c[0] as f32 / 255.0,
                        c[1] as f32 / 255.0,
                        c[2] as f32 / 255.0,
                        c[3] as f32 / 255.0,
                    ],
                };
                for f in [gv.pos[0], gv.pos[1], gv.uv[0], gv.uv[1], gv.color[0], gv.color[1], gv.color[2], gv.color[3]] {
                    vbytes.extend_from_slice(&f.to_le_bytes());
                }
            }
            let mut ibytes = Vec::with_capacity(mesh.indices.len() * 4);
            for &i in &mesh.indices {
                ibytes.extend_from_slice(&i.to_le_bytes());
            }

            let vb = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ff6-egui-vb"),
                size: vbytes.len() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&vb, 0, &vbytes);

            let ib = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ff6-egui-ib"),
                size: ibytes.len() as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&ib, 0, &ibytes);

            egui_draws.push(DrawMesh {
                vb,
                ib,
                idx_count: mesh.indices.len() as u32,
                tex_id: mesh.texture_id,
                scissor: [x0, y0, x1 - x0, y1 - y0],
            });
        }

        let frame = self.surface.get_current_texture()?;
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("ff6-frame-encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ff6-main-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            // 1. Draw 256x224 SNES framebuffer
            pass.set_pipeline(&self.fb_pipeline);
            pass.set_bind_group(0, &self.fb_bind_group, &[]);
            pass.draw(0..6, 0..1);

            // 2. Draw egui Dev Overlay on top
            if !egui_draws.is_empty() {
                pass.set_pipeline(&self.egui_pipeline);
                pass.set_bind_group(0, &self.egui_screen_bind_group, &[]);
                for draw in &egui_draws {
                    if let Some(tex) = self.egui_textures.get(&draw.tex_id) {
                        pass.set_scissor_rect(
                            draw.scissor[0],
                            draw.scissor[1],
                            draw.scissor[2],
                            draw.scissor[3],
                        );
                        pass.set_bind_group(1, &tex.bind_group, &[]);
                        pass.set_vertex_buffer(0, draw.vb.slice(..));
                        pass.set_index_buffer(draw.ib.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..draw.idx_count, 0, 0..1);
                    }
                }
            }
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        frame.present();
        Ok(())
    }
}

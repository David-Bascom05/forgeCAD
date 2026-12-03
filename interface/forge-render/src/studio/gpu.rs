//! The path tracer on the GPU: its buffers, the trace and show passes, and the picture back.
//! The same on Vulkan, Metal, DX12 and WebGPU: compute shaders, storage buffers within WebGPU's
//! default limits (seven per stage), no extensions.

use super::bsdf::{Bsdf, Lut};
use super::env::Env;
use super::scene::Built;
use super::{Backdrop, Settings, View};
use wgpu::util::DeviceExt;

const TRACE: &str = include_str!("trace.wgsl");
const SHOW: &str = include_str!("show.wgsl");
const DENOISE: &str = include_str!("denoise.wgsl");

/// The denoiser's passes: prepare, five a-trous steps, finish; each pass's uniform 256 bytes
/// apart (the alignment a dynamic offset needs everywhere).
const PASSES: u64 = 7;
/// The denoiser's passes: prepare, five steps, finish.
pub const DENOISE_PASSES: u32 = PASSES as u32;
const SLOT: u64 = 256;

struct Denoiser {
    layout: wgpu::BindGroupLayout,
    prepare: wgpu::ComputePipeline,
    atrous: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
    uniforms: wgpu::Buffer,
    a: wgpu::Buffer,
    b: wgpu::Buffer,
    /// (src b, dst a) and (src a, dst b).
    groups: Option<[wgpu::BindGroup; 2]>,
    show_group: Option<wgpu::BindGroup>,
}

impl Denoiser {
    fn new(device: &wgpu::Device, px: usize) -> Denoiser {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("studio denoise"),
            source: wgpu::ShaderSource::Wgsl(DENOISE.into()),
        });
        let buf = |b: u32, ty: wgpu::BufferBindingType, dynamic: bool| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("studio denoise"),
            entries: &[
                buf(0, wgpu::BufferBindingType::Uniform, true),
                buf(1, read, false),
                buf(2, read, false),
                buf(3, read, false),
                buf(4, wgpu::BufferBindingType::Storage { read_only: false }, false),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("studio denoise"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Denoiser {
            prepare: pipe("prepare"),
            atrous: pipe("atrous"),
            finish: pipe("finish"),
            layout,
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("studio denoise passes"),
                size: PASSES * SLOT,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            a: storage(device, "studio denoise a", &vec![0u8; px * 16], true),
            b: storage(device, "studio denoise b", &vec![0u8; px * 16], true),
            groups: None,
            show_group: None,
        }
    }
}

/// WebGPU's guaranteed largest storage binding: a scene past it is refused, not truncated.
pub const MAX_BINDING: u64 = 128 << 20;

pub struct Tracer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    trace: wgpu::ComputePipeline,
    show: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    show_params: wgpu::Buffer,
    nodes: wgpu::Buffer,
    tris: wgpu::Buffer,
    instances: wgpu::Buffer,
    materials: wgpu::Buffer,
    env: wgpu::Buffer,
    accum: wgpu::Buffer,
    aov: wgpu::Buffer,
    pub picture: wgpu::Texture,
    pub picture_view: wgpu::TextureView,
    trace_group: Option<wgpu::BindGroup>,
    show_group: Option<wgpu::BindGroup>,
    /// The decals (`decal.rs`): each triangle's bits, the images, the records; and their group.
    decal_mask: wgpu::Texture,
    decal_images: wgpu::Texture,
    decal_records: wgpu::Buffer,
    decal_sampler: wgpu::Sampler,
    decal_group: Option<wgpu::BindGroup>,
    denoiser: Denoiser,
    /// Whether `picture` shows the denoised sum.
    pub denoised: bool,
    pub size: (u32, u32),
    /// Samples summed so far.
    pub samples: u32,
    top: u32,
    placements: u32,
    lut_at: u32,
    env_size: (u32, u32),
}

fn storage(device: &wgpu::Device, label: &str, words: &[u8], write: bool) -> wgpu::Buffer {
    let mut usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
    if write {
        usage |= wgpu::BufferUsages::COPY_SRC;
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: words,
        usage,
    })
}

fn bytes<T: ToBytes>(v: &[T]) -> Vec<u8> {
    v.iter().flat_map(|x| x.le()).collect()
}

trait ToBytes {
    fn le(&self) -> [u8; 4];
}
impl ToBytes for u32 {
    fn le(&self) -> [u8; 4] {
        self.to_le_bytes()
    }
}
impl ToBytes for f32 {
    fn le(&self) -> [u8; 4] {
        self.to_le_bytes()
    }
}

fn picture(device: &wgpu::Device, size: (u32, u32)) -> (wgpu::Texture, wgpu::TextureView) {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("studio picture"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let v = t.create_view(&Default::default());
    (t, v)
}

/// The materials' records (4 vec4s each) and the tables after them; where the tables start.
pub fn material_words(materials: &[Bsdf], lut: &Lut) -> (Vec<f32>, u32) {
    let mut v = Vec::new();
    for m in materials {
        v.extend([m.base.x, m.base.y, m.base.z, m.metal]);
        v.extend([m.f82.x, m.f82.y, m.f82.z, m.rough]);
        v.extend([m.ior, m.transmission, m.coat, m.coat_rough]);
        v.extend([0.0; 4]);
    }
    let at = (v.len() / 4) as u32;
    v.extend(lut.flat());
    while v.len() % 4 != 0 {
        v.push(0.0);
    }
    (v, at)
}

impl Tracer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, size: (u32, u32)) -> Tracer {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("studio trace"),
            source: wgpu::ShaderSource::Wgsl(TRACE.into()),
        });
        let show_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("studio show"),
            source: wgpu::ShaderSource::Wgsl(SHOW.into()),
        });
        let pipeline = |m: &wgpu::ShaderModule, entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: m,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let trace = pipeline(&module, "trace_main");
        let show = pipeline(&show_module, "show_main");
        let uniform = |label: &str, n: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: n,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let empty = |label: &str| storage(device, label, &[0u8; 64], false);
        let (picture, picture_view) = picture(device, size);
        let px = (size.0 * size.1) as usize;
        let decal_records = uniform(
            "studio decals",
            crate::decal::records_bytes(&[], &[]).len() as u64,
        );
        Tracer {
            decal_mask: crate::decal::mask_texture(device, queue, &[]),
            decal_images: crate::decal::upload_layers(device, queue, &[], &[]),
            decal_records,
            decal_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("studio decal"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            decal_group: None,
            device: device.clone(),
            queue: queue.clone(),
            trace,
            show,
            params: uniform("studio params", 160),
            show_params: uniform("studio show params", 16),
            nodes: empty("studio nodes"),
            tris: empty("studio tris"),
            instances: empty("studio instances"),
            materials: empty("studio materials"),
            env: empty("studio env"),
            accum: storage(device, "studio accum", &vec![0u8; px * 16], true),
            aov: storage(device, "studio aov", &vec![0u8; px * 32], true),
            picture,
            picture_view,
            trace_group: None,
            show_group: None,
            denoiser: Denoiser::new(device, px),
            denoised: false,
            size,
            samples: 0,
            top: 0,
            placements: 0,
            lut_at: 0,
            env_size: (1, 1),
        }
    }

    /// A new scene: its hierarchy and the appearances its placements name. Refused when a
    /// buffer would pass WebGPU's binding limit.
    pub fn set_scene(&mut self, built: &Built, materials: &[Bsdf], lut: &Lut) -> Result<(), String> {
        let (nodes, tris, inst) = built.words();
        for (what, n) in [
            ("nodes", nodes.len()),
            ("triangles", tris.len()),
            ("placements", inst.len()),
        ] {
            if (n * 4) as u64 > MAX_BINDING {
                return Err(format!(
                    "the scene's {what} need {} MB, past the GPU's 128 MB",
                    (n * 4) >> 20
                ));
            }
        }
        let (mats, at) = material_words(materials, lut);
        self.nodes = storage(&self.device, "studio nodes", &bytes(&nodes), false);
        self.tris = storage(&self.device, "studio tris", &bytes(&tris), false);
        self.instances = storage(&self.device, "studio instances", &bytes(&inst), false);
        self.materials = storage(&self.device, "studio materials", &bytes(&mats), false);
        // the decals: none, a one-texel stand-in the shader never reads past its zero bits
        let hashes = crate::decal::layers_of(&built.decals);
        self.decal_mask = crate::decal::mask_texture(&self.device, &self.queue, &built.decal_mask);
        self.decal_images = crate::decal::upload_layers(&self.device, &self.queue, &built.decals, &hashes);
        self.queue.write_buffer(
            &self.decal_records,
            0,
            &crate::decal::records_bytes(&built.decals, &hashes),
        );
        self.decal_group = None;
        self.top = built.top;
        self.placements = built.instances.len() as u32;
        self.lut_at = at;
        self.trace_group = None;
        self.denoiser.groups = None;
        self.reset();
        Ok(())
    }

    /// Only the appearances changed: the same hierarchy.
    pub fn set_materials(&mut self, materials: &[Bsdf], lut: &Lut) {
        let (mats, at) = material_words(materials, lut);
        self.materials = storage(&self.device, "studio materials", &bytes(&mats), false);
        self.lut_at = at;
        self.trace_group = None;
        self.reset();
    }

    pub fn set_env(&mut self, env: &Env) {
        self.env = storage(&self.device, "studio env", &bytes(&env.words()), false);
        self.env_size = (env.w as u32, env.h as u32);
        self.trace_group = None;
        self.reset();
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        if size == self.size {
            return;
        }
        let px = (size.0 * size.1) as usize;
        self.accum = storage(&self.device, "studio accum", &vec![0u8; px * 16], true);
        self.aov = storage(&self.device, "studio aov", &vec![0u8; px * 32], true);
        (self.picture, self.picture_view) = picture(&self.device, size);
        self.denoiser = Denoiser::new(&self.device, px);
        self.size = size;
        self.samples = 0;
        self.trace_group = None;
        self.show_group = None;
    }

    /// Starts the sum again: anything about the picture changed.
    pub fn reset(&mut self) {
        self.samples = 0;
        let mut e = self.device.create_command_encoder(&Default::default());
        e.clear_buffer(&self.accum, 0, None);
        e.clear_buffer(&self.aov, 0, None);
        self.queue.submit([e.finish()]);
    }

    fn group(&mut self) {
        if self.decal_group.is_none() {
            let images = self.decal_images.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            let mask = self.decal_mask.create_view(&Default::default());
            self.decal_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("studio decals"),
                layout: &self.trace.get_bind_group_layout(1),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&mask),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.decal_records.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&images),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.decal_sampler),
                    },
                ],
            }));
        }
        if self.trace_group.is_none() {
            let layout = self.trace.get_bind_group_layout(0);
            let entries: Vec<wgpu::BindGroupEntry> = [
                &self.params,
                &self.nodes,
                &self.tris,
                &self.instances,
                &self.materials,
                &self.env,
                &self.accum,
                &self.aov,
            ]
            .iter()
            .enumerate()
            .map(|(k, b)| wgpu::BindGroupEntry {
                binding: k as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
            self.trace_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("studio trace"),
                layout: &layout,
                entries: &entries,
            }));
        }
        if self.show_group.is_none() {
            let layout = self.show.get_bind_group_layout(0);
            self.show_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("studio show"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.show_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.accum.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&self.picture_view),
                    },
                ],
            }));
        }
    }

    fn params(&self, view: &View, s: &Settings, y0: u32) -> Vec<u8> {
        let (w, h) = self.size;
        let aspect = w as f32 / h as f32;
        let ty = (view.fovy * 0.5).tan();
        let tx = ty * aspect;
        let sc = |v: [f32; 3], k: f32| [v[0] * k, v[1] * k, v[2] * k];
        let right = sc(view.right, tx);
        let up = sc(view.up, ty);
        let (ground_z, ground_on, ground_mat) = match s.ground {
            Some((z, m)) => (z, 1.0, m as f32),
            None => (0.0, 0.0, 0.0),
        };
        let (back_mode, back) = match s.backdrop {
            Backdrop::Environment => (0.0, [0.0; 3]),
            Backdrop::Colour(c) => (1.0, c),
            Backdrop::Transparent => (2.0, [0.0; 3]),
        };
        let mut v: Vec<u32> = vec![w, h, self.samples, s.seed];
        v.extend([self.top, self.env_size.0, self.env_size.1, s.bounces]);
        v.extend([self.lut_at, self.placements, 1, y0]);
        let f = |x: f32| x.to_bits();
        v.extend([f(view.eye[0]), f(view.eye[1]), f(view.eye[2]), f(view.parallel)]);
        v.extend([f(right[0]), f(right[1]), f(right[2]), 0]);
        v.extend([f(up[0]), f(up[1]), f(up[2]), 0]);
        v.extend([
            f(view.forward[0]),
            f(view.forward[1]),
            f(view.forward[2]),
            f(view.aperture),
        ]);
        v.extend([f(view.focus), f(s.env_turn), f(s.env_strength), f(s.clamp)]);
        v.extend([f(ground_z), f(ground_on), f(ground_mat), f(back_mode)]);
        v.extend([f(back[0]), f(back[1]), f(back[2]), 0]);
        bytes(&v)
    }

    /// `n` more samples per pixel.
    pub fn step(&mut self, view: &View, settings: &Settings, n: u32) {
        for _ in 0..n {
            self.trace_rows(view, settings, 0, self.size.1);
            self.samples += 1;
        }
    }

    /// The next sample in rows `y0..y0 + rows` only (`rows` a multiple of 8, or to the bottom):
    /// a sample traced a band at a time, counted with `sample_done` when its last band is in.
    pub fn trace_rows(&mut self, view: &View, settings: &Settings, y0: u32, rows: u32) {
        self.group();
        let w = self.size.0;
        self.queue
            .write_buffer(&self.params, 0, &self.params(view, settings, y0));
        let mut e = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.trace);
            pass.set_bind_group(0, self.trace_group.as_ref(), &[]);
            pass.set_bind_group(1, self.decal_group.as_ref(), &[]);
            pass.dispatch_workgroups(w.div_ceil(8), rows.div_ceil(8), 1);
        }
        self.queue.submit([e.finish()]);
    }

    /// Every row of the next sample is traced (`trace_rows`): it counts.
    pub fn sample_done(&mut self) {
        self.samples += 1;
    }

    /// The sum so far into `picture`, exposed by `ev` stops; denoised first when asked.
    pub fn show(&mut self, ev: f32, denoise: bool) {
        self.group();
        if denoise {
            self.denoise(0..DENOISE_PASSES);
        }
        self.show_pass(ev, denoise);
    }

    /// The denoiser's pass `k` of `DENOISE_PASSES` (0 reads the sum as it is) in rows
    /// `y0..y0 + rows` only (a multiple of 8, or to the bottom): a denoise spread over frames,
    /// each pass over every row before the next; `show_denoised` after the last.
    pub fn denoise_rows(&mut self, k: u32, y0: u32, rows: u32) {
        self.group();
        let w = self.size.0;
        if k == 0 && y0 == 0 {
            // its bind groups made, its uniforms written (no pass run)
            self.denoise(0..0);
        }
        let dn = &self.denoiser;
        // the pass's first row, in its uniforms' last word
        let at = k as u64 * SLOT + 28;
        self.queue.write_buffer(&dn.uniforms, at, &y0.to_le_bytes());
        let groups = dn.groups.as_ref().expect("made with the first pass");
        let (pipeline, g) = match k {
            0 => (&dn.prepare, &groups[0]),
            6 => (&dn.finish, &groups[0]),
            k if k % 2 == 1 => (&dn.atrous, &groups[1]),
            _ => (&dn.atrous, &groups[0]),
        };
        let mut e = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, g, &[k * SLOT as u32]);
            pass.dispatch_workgroups(w.div_ceil(8), rows.div_ceil(8), 1);
        }
        self.queue.submit([e.finish()]);
    }

    /// The denoised mean (every pass of `denoise_rows` run) into `picture`.
    pub fn show_denoised(&mut self, ev: f32) {
        self.group();
        self.show_pass(ev, true);
    }

    fn show_pass(&mut self, ev: f32, denoise: bool) {
        self.denoised = denoise;
        let n = if denoise { 1.0 } else { self.samples as f32 };
        let v = [n, 2f32.powf(ev), 0.0, 0.0];
        self.queue.write_buffer(&self.show_params, 0, &bytes(&v));
        let (w, h) = self.size;
        if denoise && self.denoiser.show_group.is_none() {
            let layout = self.show.get_bind_group_layout(0);
            self.denoiser.show_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("studio show denoised"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.show_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.denoiser.a.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&self.picture_view),
                    },
                ],
            }));
        }
        let group = if denoise {
            &self.denoiser.show_group
        } else {
            &self.show_group
        };
        let mut e = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.show);
            pass.set_bind_group(0, group.as_ref(), &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        self.queue.submit([e.finish()]);
    }

    /// The denoiser's passes `passes` (all: the denoised mean into its first buffer).
    fn denoise(&mut self, passes: std::ops::Range<u32>) {
        let (w, h) = self.size;
        let dn = &mut self.denoiser;
        if dn.groups.is_none() {
            let group = |src: &wgpu::Buffer, dst: &wgpu::Buffer| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("studio denoise"),
                    layout: &dn.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &dn.uniforms,
                                offset: 0,
                                size: wgpu::BufferSize::new(32),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.accum.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.aov.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: src.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: dst.as_entire_binding(),
                        },
                    ],
                })
            };
            dn.groups = Some([group(&dn.b, &dn.a), group(&dn.a, &dn.b)]);
        }
        // the passes' uniforms: prepare, steps 1..16, finish (written as the first pass goes)
        if passes.start == 0 {
            self.write_denoise_uniforms(w, h);
        }
        let dn = &self.denoiser;
        let groups = dn.groups.as_ref().expect("made above");
        let mut e = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = e.begin_compute_pass(&Default::default());
            let (gx, gy) = (w.div_ceil(8), h.div_ceil(8));
            // prepare: into a; steps: a -> b -> a -> b -> a -> b; finish: b -> a
            for k in passes {
                let (pipeline, g) = match k {
                    0 => (&dn.prepare, &groups[0]),
                    6 => (&dn.finish, &groups[0]),
                    k if k % 2 == 1 => (&dn.atrous, &groups[1]),
                    _ => (&dn.atrous, &groups[0]),
                };
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, g, &[k * SLOT as u32]);
                pass.dispatch_workgroups(gx, gy, 1);
            }
        }
        self.queue.submit([e.finish()]);
    }

    fn write_denoise_uniforms(&mut self, w: u32, h: u32) {
        let dn = &self.denoiser;
        let mut u = vec![0u8; (PASSES * SLOT) as usize];
        for k in 0..PASSES as usize {
            let step = if (1..6).contains(&k) { 1u32 << (k - 1) } else { 1 };
            let sigma_c = 4.0f32;
            let words: [u32; 8] = [
                w,
                h,
                step,
                self.samples,
                sigma_c.to_bits(),
                64f32.to_bits(),
                1.0f32.to_bits(),
                0,
            ];
            u[k * SLOT as usize..][..32].copy_from_slice(&bytes(&words));
        }
        self.queue.write_buffer(&dn.uniforms, 0, &u);
    }

    /// The denoised mean, linear RGBA per pixel (after `show(_, true)`; native only).
    pub fn read_denoised(&self) -> Vec<[f32; 4]> {
        self.read_buffer(&self.denoiser.a).as_chunks::<4>().0.to_vec()
    }

    pub fn wait(&self) {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the GPU answers");
    }

    fn read_buffer(&self, src: &wgpu::Buffer) -> Vec<f32> {
        let size = src.size();
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut e = self.device.create_command_encoder(&Default::default());
        e.copy_buffer_to_buffer(src, 0, &staging, 0, size);
        self.queue.submit([e.finish()]);
        staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.wait();
        let map = staging.slice(..).get_mapped_range().expect("it was waited for");
        map.as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    /// The running mean, linear RGBA per pixel, without blocking (the browser's way).
    pub async fn read_mean_async(&self) -> Result<Vec<[f32; 4]>, String> {
        let size = self.accum.size();
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut e = self.device.create_command_encoder(&Default::default());
        e.copy_buffer_to_buffer(&self.accum, 0, &staging, 0, size);
        self.queue.submit([e.finish()]);
        #[cfg(target_arch = "wasm32")]
        {
            let slice = staging.slice(..);
            let done = js_sys::Promise::new(&mut |resolve, reject| {
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let f = if r.is_ok() { &resolve } else { &reject };
                    let _ = f.call0(&wasm_bindgen::JsValue::NULL);
                });
            });
            wasm_bindgen_futures::JsFuture::from(done)
                .await
                .map_err(|_| "the GPU could not map the picture".to_string())?;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ok = std::sync::Arc::new(std::sync::Mutex::new(None));
            let o = ok.clone();
            staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                *o.lock().expect("one writer") = Some(r.is_ok());
            });
            self.wait();
            if *ok.lock().expect("one writer") != Some(true) {
                return Err("the GPU could not map the picture".into());
            }
        }
        let n = self.samples.max(1) as f32;
        let map = staging.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
        Ok(map
            .as_chunks::<16>()
            .0
            .iter()
            .map(|b| {
                let f = |k: usize| f32::from_le_bytes(b[k * 4..k * 4 + 4].try_into().unwrap()) / n;
                [f(0), f(1), f(2), f(3)]
            })
            .collect())
    }

    /// The running mean, linear RGBA per pixel (native only: it waits).
    pub fn read_mean(&self) -> Vec<[f32; 4]> {
        let n = self.samples.max(1) as f32;
        self.read_buffer(&self.accum)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p.map(|v| v / n))
            .collect()
    }

    /// First-hit albedo + depth, normal + the luminance's square, per pixel, averaged.
    pub fn read_aov(&self) -> Vec<[f32; 8]> {
        let n = self.samples.max(1) as f32;
        self.read_buffer(&self.aov)
            .as_chunks::<8>()
            .0
            .iter()
            .map(|p| p.map(|v| v / n))
            .collect()
    }

    /// Asks for the shown picture back without waiting: `Pending::take` has it once the GPU is
    /// done (natively after a poll, in the browser after the page's event loop turns).
    pub fn start_read_rgba(&self) -> Pending {
        read_texture(&self.device, &self.queue, &self.picture)
    }

    /// The shown picture as RGBA8, rows from the top (native only: it waits).
    pub fn read_rgba(&self) -> Vec<u8> {
        let (w, h) = self.size;
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut e = self.device.create_command_encoder(&Default::default());
        e.copy_texture_to_buffer(
            self.picture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            self.picture.size(),
        );
        self.queue.submit([e.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.wait();
        let map = buffer.slice(..).get_mapped_range().expect("it was waited for");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            out.extend_from_slice(&map[y * row as usize..][..w as usize * 4]);
        }
        out
    }
}

/// Asks for an RGBA8 texture's pixels back without waiting (`Pending::take`).
pub fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Pending {
    let size = (texture.width(), texture.height());
    let (w, h) = size;
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("picture back"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = device.create_command_encoder(&Default::default());
    e.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    queue.submit([e.finish()]);
    let ready = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
    let r = ready.clone();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |res| {
        r.store(
            if res.is_ok() { 1 } else { 2 },
            std::sync::atomic::Ordering::Release,
        );
    });
    Pending {
        buffer,
        ready,
        size,
        row,
    }
}

/// A picture on its way back from the GPU.
pub struct Pending {
    buffer: wgpu::Buffer,
    ready: std::sync::Arc<std::sync::atomic::AtomicU8>,
    size: (u32, u32),
    row: u32,
}

impl Pending {
    /// The picture, RGBA8 rows from the top, once it's back; Err if the GPU couldn't give it.
    pub fn take(&self, device: &wgpu::Device) -> Option<Result<Vec<u8>, String>> {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = device.poll(wgpu::PollType::Poll);
        #[cfg(target_arch = "wasm32")]
        let _ = device;
        match self.ready.load(std::sync::atomic::Ordering::Acquire) {
            0 => None,
            2 => Some(Err("the GPU could not give the picture back".into())),
            _ => {
                let (w, h) = self.size;
                let map = self.buffer.slice(..).get_mapped_range().ok()?;
                let mut out = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h as usize {
                    out.extend_from_slice(&map[y * self.row as usize..][..w as usize * 4]);
                }
                Some(Ok(out))
            }
        }
    }
}

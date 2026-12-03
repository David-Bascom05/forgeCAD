//! Decals in the view (research/render/decal.md): forge-lang's `DecalOut`s as records the shaders
//! read, their images as layers of one array texture, and the draw that shades each decal's faces
//! again at the depth the surface drew them (`decal_vs`, `decal_fs` in render.wgsl), so nothing
//! can fight. A part without a decal draws nothing more: no pass, no binding.
//!
//! Images are decoded by `look::decode_image` (png, zune-jpeg), resampled to one square layer in
//! linear light with their alpha weighted in (a transparent edge does not bleed dark), and given a
//! whole mip chain the same way; the colour of a texel with no alpha is pulled from the coarser
//! levels, so filtering into it finds the image's own colour. The file is left as it is.

use forge_lang::decal::{DecalOut, Map};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A layer's side in texels: what a larger image is filtered down to for display.
pub const SIDE: u32 = 1024;
/// The most decals one view draws (the records' uniform array).
pub const MAX_DECALS: usize = 16;
/// Floats in a record: eight vec4 (a decal's six, then a look's paint and material).
pub const RECORD: usize = 32;
/// A record's flags (its last float): it repeats, it has an image, it is a look (its whole faces).
pub const TILE: u32 = 1;
pub const HAS_IMAGE: u32 = 2;
pub const LOOK: u32 = 4;
/// The most images kept decoded between builds.
const KEPT: usize = 32;

/// An image ready for a layer: each mip level, sRGB RGBA, straight alpha, finest first.
#[derive(Debug, PartialEq)]
pub struct DecalImage {
    pub hash: u128,
    pub levels: Vec<Vec<u8>>,
}

/// One decal as the view draws it.
#[derive(Clone, Debug)]
pub struct DecalDraw {
    pub id: String,
    /// The part's faces it lies on (the mesh's face numbers).
    pub faces: Vec<u32>,
    /// What the shader reads, its layer left to the upload.
    pub record: [f32; RECORD],
    /// Its image (a look of colour alone has none).
    pub image: Option<Arc<DecalImage>>,
    /// A look (`look.rs`): drawn under the decals, its whole faces.
    pub look: bool,
}

/// The decals of a part, in stacking order (later over earlier), and a key that changes with
/// them.
#[derive(Clone, Debug, Default)]
pub struct Decals {
    pub key: u64,
    pub list: Vec<DecalDraw>,
    /// The run's decals as forge-lang made them (all, drawn or not): what the grips edit.
    pub outs: Vec<DecalOut>,
}

fn to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0 + 0.5) as u8
}

/// Premultiplied linear RGBA, `w` x `h`.
struct Img {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

/// Resampled along x to `nw` texels with a tent filter as wide as the scale (a box-like average
/// going down, linear going up).
fn resample_x(src: &Img, nw: usize) -> Img {
    let scale = src.w as f32 / nw as f32;
    let support = scale.max(1.0);
    let mut px = vec![[0.0; 4]; nw * src.h];
    for x in 0..nw {
        let centre = (x as f32 + 0.5) * scale;
        let lo = ((centre - support).floor().max(0.0)) as usize;
        let hi = ((centre + support).ceil() as usize).min(src.w);
        let mut taps = vec![];
        let mut total = 0.0;
        for sx in lo..hi {
            let d = ((sx as f32 + 0.5) - centre).abs() / support;
            let wt = (1.0 - d).max(0.0);
            if wt > 0.0 {
                taps.push((sx, wt));
                total += wt;
            }
        }
        if taps.is_empty() {
            taps.push(((centre as usize).min(src.w - 1), 1.0));
            total = 1.0;
        }
        for y in 0..src.h {
            let mut acc = [0.0f32; 4];
            for &(sx, wt) in &taps {
                let s = src.px[y * src.w + sx];
                for k in 0..4 {
                    acc[k] += s[k] * wt;
                }
            }
            px[y * nw + x] = acc.map(|a| a / total);
        }
    }
    Img { w: nw, h: src.h, px }
}

fn transpose(m: &Img) -> Img {
    let mut px = vec![[0.0; 4]; m.w * m.h];
    for y in 0..m.h {
        for x in 0..m.w {
            px[x * m.h + y] = m.px[y * m.w + x];
        }
    }
    Img { w: m.h, h: m.w, px }
}

/// Half each way, the four averaged (premultiplied, so alpha weighs the colour).
fn halve(m: &Img) -> Img {
    let (w, h) = ((m.w / 2).max(1), (m.h / 2).max(1));
    let mut px = vec![[0.0; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let s = m.px[(2 * y + dy).min(m.h - 1) * m.w + (2 * x + dx).min(m.w - 1)];
                for k in 0..4 {
                    acc[k] += s[k] * 0.25;
                }
            }
            px[y * w + x] = acc;
        }
    }
    Img { w, h, px }
}

/// An image's layer and mips from its RGBA (sRGB, straight alpha).
pub fn layer_of(w: u32, h: u32, rgba: &[u8], side: u32, hash: u128) -> DecalImage {
    let (w, h) = (w as usize, h as usize);
    let px = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .take(w * h)
        .map(|[r, g, b, a]| {
            let a = *a as f32 / 255.0;
            [to_linear(*r) * a, to_linear(*g) * a, to_linear(*b) * a, a]
        })
        .collect();
    let src = Img { w, h, px };
    let s = side as usize;
    let level0 = transpose(&resample_x(&transpose(&resample_x(&src, s)), s));
    let mut chain = vec![level0];
    while chain.last().is_some_and(|m| m.w > 1) {
        let next = halve(chain.last().expect("one"));
        chain.push(next);
    }
    // straight colour per level; where there is (next to) no alpha, the coarser level's colour
    let mut straight: Vec<Vec<[f32; 4]>> = vec![vec![]; chain.len()];
    for k in (0..chain.len()).rev() {
        let m = &chain[k];
        let mut out = Vec::with_capacity(m.px.len());
        for y in 0..m.h {
            for x in 0..m.w {
                let p = m.px[y * m.w + x];
                let c = if p[3] > 1e-4 {
                    [p[0] / p[3], p[1] / p[3], p[2] / p[3]]
                } else if k + 1 < chain.len() {
                    let up = &chain[k + 1];
                    let q = straight[k + 1][(y / 2).min(up.h - 1) * up.w + (x / 2).min(up.w - 1)];
                    [q[0], q[1], q[2]]
                } else {
                    [0.0; 3]
                };
                out.push([c[0], c[1], c[2], p[3]]);
            }
        }
        straight[k] = out;
    }
    let levels = straight
        .iter()
        .map(|l| {
            l.iter()
                .flat_map(|p| {
                    [
                        to_srgb(p[0]),
                        to_srgb(p[1]),
                        to_srgb(p[2]),
                        (p[3] * 255.0 + 0.5) as u8,
                    ]
                })
                .collect()
        })
        .collect();
    DecalImage { hash, levels }
}

static IMAGES: Mutex<Option<HashMap<u128, Arc<DecalImage>>>> = Mutex::new(None);

/// The file's image ready for a layer, decoded once per content (its hash).
pub fn image_of(path: &std::path::Path, hash: u128) -> Option<Arc<DecalImage>> {
    if let Ok(m) = IMAGES.lock()
        && let Some(i) = m.as_ref().and_then(|m| m.get(&hash))
    {
        return Some(i.clone());
    }
    let bytes = forge_dirs::fs::read(path).ok()?;
    let (w, h, rgba) = crate::look::decode_image(&bytes)?;
    let img = Arc::new(layer_of(w, h, &rgba, SIDE, hash));
    if let Ok(mut m) = IMAGES.lock() {
        let m = m.get_or_insert_with(HashMap::new);
        if m.len() >= KEPT {
            m.clear();
        }
        m.insert(hash, img.clone());
    }
    Some(img)
}

/// The shader's record of a decal: origin (w the mode: 0 planar, 1 cylinder), x (w the radius),
/// y (w the centre's angle), z (w its height), the size and the turn's cosine and sine, then
/// opacity, mirror, the layer.
pub fn record(d: &DecalOut) -> [f32; RECORD] {
    let f = &d.frame;
    let (o, x, y, z) = (f.origin, f.x().get(), f.y().get(), f.z().get());
    let (mode, radius) = match d.map {
        Map::Planar => (0.0, 0.0),
        Map::Cylinder { radius } => (1.0, radius as f32),
    };
    let c = |v: f64| v as f32;
    [
        c(o.x),
        c(o.y),
        c(o.z),
        mode,
        c(x.x),
        c(x.y),
        c(x.z),
        radius,
        c(y.x),
        c(y.y),
        c(y.z),
        c(d.at[0]),
        c(z.x),
        c(z.y),
        c(z.z),
        c(d.at[1]),
        c(d.size[0]),
        c(d.size[1]),
        c(forge_math::dmath::cos(d.rotate)),
        c(forge_math::dmath::sin(d.rotate)),
        c(d.opacity),
        if d.mirror { 1.0 } else { 0.0 },
        0.0,
        0.0,
        // no paint, the material kept, an image
        0.0,
        0.0,
        0.0,
        0.0,
        -1.0,
        -1.0,
        -1.0,
        HAS_IMAGE as f32,
    ]
}

/// `decal_fs`'s (u, v) of a point in the part's frame, in f32 as the shader works it.
pub fn uv(r: &[f32; RECORD], p: [f32; 3]) -> [f32; 2] {
    let v3 = |k: usize| [r[k], r[k + 1], r[k + 2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let o = v3(0);
    let q = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
    let (s, t) = if r[3] < 0.5 {
        (dot(q, v3(4)), dot(q, v3(8)))
    } else {
        let a = dot(q, v3(8)).atan2(dot(q, v3(4))) - r[11];
        let tau = std::f32::consts::TAU;
        let a = a - tau * (a / tau).round();
        (a * r[7], dot(q, v3(12)) - r[15])
    };
    let (c, sn) = (r[18], r[19]);
    let (s, t) = (c * s + sn * t, -sn * s + c * t);
    let u = s / r[16] + 0.5;
    let v = 0.5 - t / r[17];
    [if r[21] > 0.5 { 1.0 - u } else { u }, v]
}

/// The decals of a run as the view draws them: those with faces and an image that decodes, the
/// first `MAX_DECALS`.
pub fn of_run(decals: &[DecalOut]) -> Vec<DecalDraw> {
    decals
        .iter()
        .filter(|d| !d.faces.is_empty())
        .filter_map(|d| {
            let image = image_of(d.path.as_deref()?, d.hash)?;
            Some(DecalDraw {
                id: d.id.clone(),
                faces: d.faces.clone(),
                record: record(d),
                image: Some(image),
                look: false,
            })
        })
        .take(MAX_DECALS)
        .collect()
}

/// A look's paint (linear colour, or none) and material (metal, roughness, coat; -1 kept), from
/// its appearance (by name in `lib`) changed by what it gives.
pub fn paint_of(
    l: &forge_lang::look::LookOut,
    lib: &crate::studio::appearance::Appearances,
) -> ([f32; 4], [f32; 3]) {
    let srgb = |v: f64| crate::studio::appearance::srgb_to_linear((v.clamp(0.0, 1.0) * 255.0).round() as u8);
    let from = l
        .appearance
        .as_deref()
        .and_then(|n| lib.find(n))
        .map(|a| a.bsdf_for(None));
    let mut paint = from.map_or([0.0; 4], |b| [b.base.x, b.base.y, b.base.z, 1.0]);
    let mut mat = from.map_or([-1.0; 3], |b| {
        [b.metal, b.rough, if b.coat > 0.0 { 1.0 } else { 0.0 }]
    });
    if let Some(c) = l.colour {
        paint = [srgb(c[0]), srgb(c[1]), srgb(c[2]), 1.0];
    }
    if let Some(m) = l.metal {
        mat[0] = if m { 1.0 } else { 0.0 };
    }
    if let Some(r) = l.rough {
        mat[1] = r as f32;
    }
    if let Some(c) = l.coat {
        mat[2] = if c { 1.0 } else { 0.0 };
    }
    (paint, mat)
}

/// A look's records: one per placement of its texture (or one for its faces, with none).
pub fn look_records(
    l: &forge_lang::look::LookOut,
    lib: &crate::studio::appearance::Appearances,
) -> Vec<DecalDraw> {
    use forge_lang::look::TexMap;
    let (paint, mat) = paint_of(l, lib);
    let image = l
        .texture
        .as_ref()
        .and_then(|t| image_of(t.path.as_deref()?, t.hash));
    let c = |v: f64| v as f32;
    let one = |faces: Vec<u32>,
               mode: f32,
               radius: f32,
               f: &forge_math::Frame,
               scale: f64,
               rotate: f64,
               tiled: bool| {
        let (o, x, y, z) = (f.origin, f.x().get(), f.y().get(), f.z().get());
        let flags = LOOK | if image.is_some() { HAS_IMAGE } else { 0 } | if tiled { TILE } else { 0 };
        DecalDraw {
            id: l.id.clone(),
            faces,
            record: [
                c(o.x),
                c(o.y),
                c(o.z),
                mode,
                c(x.x),
                c(x.y),
                c(x.z),
                radius,
                c(y.x),
                c(y.y),
                c(y.z),
                0.0,
                c(z.x),
                c(z.y),
                c(z.z),
                0.0,
                c(scale),
                c(scale),
                c(forge_math::dmath::cos(rotate)),
                c(forge_math::dmath::sin(rotate)),
                1.0,
                0.0,
                0.0,
                0.0,
                paint[0],
                paint[1],
                paint[2],
                paint[3],
                mat[0],
                mat[1],
                mat[2],
                flags as f32,
            ],
            image: image.clone(),
            look: true,
        }
    };
    match (&l.texture, image.is_some()) {
        (Some(t), true) => t
            .places
            .iter()
            .map(|p| {
                let (mode, radius) = match p.map {
                    TexMap::Planar => (0.0, 0.0),
                    TexMap::Cylinder { radius } => (1.0, radius as f32),
                    TexMap::Sphere { radius } => (2.0, radius as f32),
                    TexMap::Box => (3.0, 0.0),
                };
                one(p.faces.clone(), mode, radius, &p.frame, t.scale, t.rotate, true)
            })
            .collect(),
        _ => vec![one(
            l.faces.clone(),
            0.0,
            0.0,
            &forge_math::Frame::WORLD,
            1.0,
            0.0,
            false,
        )],
    }
}

/// A run's looks and decals as the view draws them: the looks first (later over earlier), then
/// the decals over them; the first `MAX_DECALS` records.
pub fn of_run_all(
    looks: &[forge_lang::look::LookOut],
    decals: &[DecalOut],
    lib: &crate::studio::appearance::Appearances,
) -> Vec<DecalDraw> {
    let mut list: Vec<DecalDraw> = looks
        .iter()
        .filter(|l| !l.faces.is_empty())
        .flat_map(|l| look_records(l, lib))
        .collect();
    list.extend(of_run(decals));
    list.truncate(MAX_DECALS);
    list
}

/// What the view draws of a list: each record's faces, a decal's split by the look under them
/// (the latest look on each face), as (faces, code): the record's index, and the look's + 1 above
/// bit 8 (0: none), so the decal's ink blends into the look and not the part's own colour.
pub fn draws_of(list: &[DecalDraw]) -> Vec<(Vec<u32>, u32)> {
    let mut out = vec![];
    for (k, d) in list.iter().enumerate() {
        if d.look {
            out.push((d.faces.clone(), k as u32));
            continue;
        }
        let mut groups: Vec<(u32, Vec<u32>)> = vec![];
        for &f in &d.faces {
            let under = list[..k]
                .iter()
                .rposition(|x| x.look && x.faces.contains(&f))
                .map_or(0, |j| j as u32 + 1);
            match groups.iter_mut().find(|g| g.0 == under) {
                Some(g) => g.1.push(f),
                None => groups.push((under, vec![f])),
            }
        }
        for (under, faces) in groups {
            out.push((faces, k as u32 | (under << 8)));
        }
    }
    out
}

/// A key of what decals draw: their records, faces and images.
pub fn key_of(list: &[DecalDraw]) -> u64 {
    let mut b: Vec<u8> = vec![];
    for d in list {
        b.extend(d.record.iter().flat_map(|x| x.to_le_bytes()));
        b.extend(d.faces.iter().flat_map(|x| x.to_le_bytes()));
        b.extend(d.image.as_ref().map_or(0, |i| i.hash).to_le_bytes());
    }
    // never 0, which is "none"
    (forge_math::hash::hash128(&b) as u64) | 1
}

/// (placement, decal) pairs as the instance buffer holds them.
pub fn instance_bytes(pairs: &[[u32; 2]]) -> Vec<u8> {
    pairs.iter().flatten().flat_map(|x| x.to_le_bytes()).collect()
}

/// The GPU side: the records, the images' layers, the instances (placement, decal) a frame draws.
pub struct Gpu {
    pub layout: wgpu::BindGroupLayout,
    pub records: wgpu::Buffer,
    pub instances: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// The array texture, its layers' image hashes, and its bind group.
    texture: Option<(wgpu::Texture, Vec<u128>, wgpu::BindGroup)>,
    pub key: u64,
    /// Each draw: the part, its faces, and its code (`draws_of`: the record, the look under it).
    pub draws: Vec<(u32, Vec<u32>, u32)>,
}

/// The records' bytes: `MAX_DECALS` records.
const RECORDS_BYTES: u64 = (MAX_DECALS * RECORD * 4) as u64;
/// Instances a frame may draw: (placement, decal), 8 bytes each.
pub const INSTANCES: usize = 256;

impl Gpu {
    pub fn new(device: &wgpu::Device) -> Gpu {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("decals"),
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
                        view_dimension: wgpu::TextureViewDimension::D2Array,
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
        let records = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("decal records"),
            size: RECORDS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("decal instances"),
            size: (INSTANCES * 8) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("decal"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        Gpu {
            layout,
            records,
            instances,
            sampler,
            texture: None,
            key: 0,
            draws: vec![],
        }
    }

    /// The bind group, when there are decals to draw.
    pub fn binds(&self) -> Option<&wgpu::BindGroup> {
        self.texture
            .as_ref()
            .filter(|_| !self.draws.is_empty())
            .map(|t| &t.2)
    }

    /// Takes the decals of `part`: their records and images to the GPU, the images' layers made
    /// again only when the set of images changes. The same decals again do nothing.
    pub fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, part: u32, decals: &Decals) {
        let key = decals.key ^ u64::from(part).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        if key == self.key {
            return;
        }
        self.key = key;
        self.draws = draws_of(&decals.list)
            .into_iter()
            .map(|(faces, code)| (part, faces, code))
            .collect();
        if decals.list.is_empty() {
            return;
        }
        let hashes = layers_of(&decals.list);
        let have = self.texture.as_ref().is_some_and(|t| t.1 == hashes);
        if !have {
            let texture = upload_layers(device, queue, &decals.list, &hashes);
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            let binds = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("decals"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.records.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.texture = Some((texture, hashes.clone(), binds));
        }
        queue.write_buffer(&self.records, 0, &records_bytes(&decals.list, &hashes));
    }
}

/// The images' hashes, one layer each, in the order first used.
pub fn layers_of(list: &[DecalDraw]) -> Vec<u128> {
    let mut hashes: Vec<u128> = vec![];
    for i in list.iter().filter_map(|d| d.image.as_ref()) {
        if !hashes.contains(&i.hash) {
            hashes.push(i.hash);
        }
    }
    hashes
}

/// The records as the uniform holds them, each with its image's layer; `MAX_DECALS` of them,
/// the rest zero.
pub fn records_bytes(list: &[DecalDraw], hashes: &[u128]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(RECORDS_BYTES as usize);
    for d in list.iter().take(MAX_DECALS) {
        let mut r = d.record;
        r[22] = d
            .image
            .as_ref()
            .and_then(|i| hashes.iter().position(|h| *h == i.hash))
            .unwrap_or(0) as f32;
        bytes.extend(r.iter().flat_map(|x| x.to_le_bytes()));
    }
    bytes.resize(RECORDS_BYTES as usize, 0);
    bytes
}

/// The images as one array texture, a layer each (at least one), every mip written.
pub fn upload_layers(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    list: &[DecalDraw],
    hashes: &[u128],
) -> wgpu::Texture {
    let first = list.iter().find_map(|d| d.image.as_ref());
    let levels = first.map_or(1, |i| i.levels.len() as u32);
    let side = if first.is_none() { 1 } else { SIDE };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("decal images"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: (hashes.len() as u32).max(1),
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, h) in hashes.iter().enumerate() {
        let Some(img) = list
            .iter()
            .filter_map(|d| d.image.as_ref())
            .find(|i| i.hash == *h)
        else {
            continue;
        };
        for (m, bytes) in img.levels.iter().enumerate() {
            let s = (SIDE >> m).max(1);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: m as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * s),
                    rows_per_image: Some(s),
                },
                wgpu::Extent3d {
                    width: s,
                    height: s,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    texture
}

/// Each triangle's decal bits as a texture the tracer loads from: `MASK_W` a row.
pub const MASK_W: u32 = 4096;

pub fn mask_texture(device: &wgpu::Device, queue: &wgpu::Queue, mask: &[u32]) -> wgpu::Texture {
    let n = mask.len().max(1) as u32;
    let (w, h) = (n.min(MASK_W), n.div_ceil(MASK_W));
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("decal mask"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut words: Vec<u8> = mask.iter().flat_map(|m| m.to_le_bytes()).collect();
    words.resize((w * h * 4) as usize, 0);
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &words,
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
    texture
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::{Frame, Point3};

    fn decal(map: Map) -> DecalOut {
        DecalOut {
            id: "d".into(),
            span: Default::default(),
            file: "d.png".into(),
            path: None,
            hash: 1,
            px: (4, 2),
            names: vec![],
            faces: vec![0],
            map,
            frame: Frame::WORLD.with_origin(Point3::new(3.0, -2.0, 1.0)),
            at: [0.4, 2.0],
            size: [30.0, 12.0],
            rotate: 0.3,
            mirror: true,
            opacity: 0.5,
            plane: None,
            reads: vec![],
        }
    }

    #[test]
    fn the_shaders_uv_is_forge_langs() {
        for map in [Map::Planar, Map::Cylinder { radius: 9.0 }] {
            let d = decal(map);
            let r = record(&d);
            for p in [
                [3.0, -2.0, 1.0],
                [10.0, 4.0, 3.0],
                [-4.0, 7.0, -2.0],
                [9.0, 2.0, 5.0],
            ] {
                let want = d.uv(Point3::new(p[0] as f64, p[1] as f64, p[2] as f64));
                let got = uv(&r, p);
                assert!(
                    (want[0] as f32 - got[0]).abs() < 1e-5 && (want[1] as f32 - got[1]).abs() < 1e-5,
                    "{map:?} {p:?}: {want:?} {got:?}"
                );
            }
        }
    }

    #[test]
    fn a_layer_keeps_colour_under_no_alpha_and_halves_to_one_texel() {
        // left half opaque red, right half clear (its colour black, as editors write it)
        let mut rgba = vec![];
        for _y in 0..8 {
            for x in 0..8 {
                rgba.extend(if x < 4 { [255, 0, 0, 255] } else { [0, 0, 0, 0] });
            }
        }
        let img = layer_of(8, 8, &rgba, 16, 7);
        assert_eq!(img.levels.len(), 5);
        assert_eq!(img.levels[4].len(), 4);
        // a clear texel took red, not black: filtering towards it stays red
        let l0 = &img.levels[0];
        let at = |x: usize, y: usize| &l0[(y * 16 + x) * 4..(y * 16 + x) * 4 + 4];
        assert_eq!(at(1, 1), [255, 0, 0, 255]);
        assert_eq!(at(15, 1)[3], 0);
        assert_eq!(at(15, 1)[0], 255);
        // the last level: half covered, its colour red
        assert_eq!(img.levels[4][0], 255);
        assert!((img.levels[4][3] as i32 - 128).abs() <= 1);
    }

    #[test]
    fn srgb_round_trips() {
        for c in 0..=255u8 {
            assert_eq!(to_srgb(to_linear(c)), c);
        }
    }
}

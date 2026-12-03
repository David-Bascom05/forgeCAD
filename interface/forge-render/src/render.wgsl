struct Globals {
    view_proj: mat4x4f,
    eye: vec4f,
    // 2 / width, 2 / height, a line's half width in pixels
    px: vec4f,
    // the view's axes, for the cube
    right: vec4f,
    up: vec4f,
    forward: vec4f,
    // the view's flat background
    back: vec4f,
    // picked vertices: where (w: 0 none, 1 hovered, 2 selected)
    dots: array<vec4f, 8>,
    // for occlusion: view x and y per clip unit at distance 1, the near plane, the reach in pixels
    ao: vec4f,
    // the view cube's square, which occlusion leaves alone: left, top, right, bottom
    cube_box: vec4f,
    // the cutting plane: what's on its plus side is cut away; all zero cuts nothing
    section: vec4f,
    // a second plane, and x: 0 none, 1 what both cut goes (three quarters left), 2 what either
    // cuts goes (a quarter left); y: 1 shows only the cut faces (the end section)
    section2: vec4f,
    section_mode: vec4f,
    // the background's lower colour, and the floor's height
    back_low: vec4f,
    // the floor's colour, then its shadow: the shown box's middle (x, y) and half size
    floor: vec4f,
    footprint: vec4f,
    // the visual style: x how faces are lit (0 plain, 1 realistic, 2 monochrome, 3 illustration),
    // y 1 for edges in the part's colour, z how strong hidden edges are, w a line's half width
    style: vec4f,
    // Realistic's shadow's square on the floor: its centre x y, half its side, the floor's height
    shadow_square: vec4f,
    text: array<vec4u, 16>,
    // the colour scheme's: what's under the cursor and what's chosen
    hover: vec4f,
    chosen: vec4f,
    // the lighting style: its key and fill lights' directions (w 1: in the eye's frame, right up
    // back; 0: the world's) and colours (w strength), the room's light from below and above
    // (w: the specular's strength, the highlight's sharpness)
    key_dir: vec4f,
    key_col: vec4f,
    fill_dir: vec4f,
    fill_col: vec4f,
    room_low: vec4f,
    room_high: vec4f,
    // Realistic's environment: sky at the horizon and up, the ground far below and at the
    // horizon, how bright the horizon band, side and overhead softboxes and a grid are, the sun
    // (w strength) and its colour (w the scene's exposure)
    sky_low: vec4f,
    sky_high: vec4f,
    ground_low: vec4f,
    ground_high: vec4f,
    env_lights: vec4f,
    sun_dir: vec4f,
    sun_col: vec4f,
    // x the ground plane, y its reflections' strength, z objects' shadows, w the contact shadow
    ground: vec4f,
    // the background image: x 0 stretched, 1 tiled, 2 centred; its width, height in pixels; w a
    // texel of the sun's view, in mm
    image: vec4f,
    // the sun's view of the scene, for objects' shadows
    light_vp: mat4x4f,
    // an analysis shown on the faces: x 0 none, 1 zebra, 2 draft, 3 curvature; y draft's angle
    // (radians); z curvature's scale (1 / the radius shown at full colour); w zebra's stripes
    analysis: vec4f,
    // draft's pull direction (unit, world)
    pull: vec4f,
}
struct Placement {
    r0: vec4f,
    r1: vec4f,
    r2: vec4f,
}
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> placements: array<Placement>;
@group(0) @binding(2) var<storage, read> segments: array<vec4u>;
@group(0) @binding(3) var<storage, read> tints: array<vec4f>;

fn place(pl: Placement, p: vec3f) -> vec3f {
    let h = vec4f(p, 1.0);
    return vec3f(dot(pl.r0, h), dot(pl.r1, h), dot(pl.r2, h));
}

fn turn(pl: Placement, n: vec3f) -> vec3f {
    return vec3f(dot(pl.r0.xyz, n), dot(pl.r1.xyz, n), dot(pl.r2.xyz, n));
}

fn unoct(v: vec2f) -> vec3f {
    let z = 1.0 - abs(v.x) - abs(v.y);
    let t = max(-z, 0.0);
    return vec3f(v.x - t * sign(v.x), v.y - t * sign(v.y), z);
}

struct Shaded {
    @invariant @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    // rgb, and how metal
    @location(2) tint: vec4f,
}

@vertex
fn surface_vs(@location(0) p: vec3f, @location(1) n: vec2f, @location(2) at: u32) -> Shaded {
    let pl = placements[at];
    let w = place(pl, p);
    return Shaded(g.view_proj * vec4f(w, 1.0), w, turn(pl, unoct(n)), tints[at]);
}

// what a shiny surface reflects: a bright sky, a band of light low down, a darker floor
fn studio(r: vec3f) -> vec3f {
    let sky = mix(vec3f(0.42, 0.44, 0.48), vec3f(0.95, 0.97, 1.0), smoothstep(0.0, 0.8, r.z));
    let floor = mix(vec3f(0.24, 0.24, 0.26), vec3f(0.40, 0.40, 0.42), smoothstep(-1.0, 0.0, r.z));
    let band = smoothstep(0.10, 0.0, abs(r.z - 0.06)) * 0.55;
    return mix(floor, sky, smoothstep(-0.04, 0.04, r.z)) + band;
}

// A tint's w: below 2, how metal (the look as it always was); from 2, an appearance's packed
// (studio::appearance::pack_tint): 2 + metal + 2 coat + 4 round(roughness x 1000).
struct Look {
    metal: f32,
    // -1: no roughness given
    rough: f32,
    coat: f32,
}

fn look_of(w: f32) -> Look {
    if w < 2.0 {
        return Look(w, -1.0, 0.0);
    }
    let k = u32(round(w - 2.0));
    return Look(f32(k & 1u), f32(k >> 2u) / 1000.0, f32((k >> 1u) & 1u));
}

// zebra: black and white bands of a striped sky in the reflection, so a kink in them is a kink in
// the surface's tangent and a bend one in its curvature
fn zebra(n: vec3f, v: vec3f) -> vec4f {
    let r = reflect(-v, n);
    let a = asin(clamp(r.z, -1.0, 1.0));
    let s = fract(a / 3.14159265 * g.analysis.w);
    let band = smoothstep(0.46, 0.5, s) - smoothstep(0.96, 1.0, s);
    let lit = 0.75 + 0.25 * max(dot(n, v), 0.0);
    return vec4f(vec3f(mix(0.08, 0.95, band) * lit), 1.0);
}

// draft: a face leaning to the pull by at least the angle green, from it red, between (too little
// draft either way) yellow
fn draft_colour(n: vec3f, v: vec3f) -> vec4f {
    let s = dot(n, normalize(g.pull.xyz));
    let lim = sin(g.analysis.y);
    var c = vec3f(0.93, 0.78, 0.20);
    if s >= lim {
        c = vec3f(0.30, 0.72, 0.38);
    } else if s <= -lim {
        c = vec3f(0.85, 0.32, 0.30);
    }
    let lit = 0.55 + 0.45 * max(dot(n, v), 0.0);
    return vec4f(c * lit, 1.0);
}

// curvature: how fast the normal turns across the pixel, along the surface (the mesh's normals,
// so a chord's error shows): convex red, concave blue, flat grey; full colour at a radius of
// 1 / scale or less
fn curvature(in: Shaded) -> vec4f {
    let n = normalize(in.n);
    let v = normalize(g.eye.xyz - in.p);
    let px = dpdx(in.p);
    let py = dpdy(in.p);
    let nx = dpdx(n);
    let ny = dpdy(n);
    let kx = dot(nx, px) / max(dot(px, px), 1e-12);
    let ky = dot(ny, py) / max(dot(py, py), 1e-12);
    let t = clamp(0.5 * (kx + ky) / max(g.analysis.z, 1e-9), -1.0, 1.0);
    let grey = vec3f(0.62);
    var c = mix(grey, vec3f(0.86, 0.22, 0.18), max(t, 0.0));
    c = mix(c, vec3f(0.20, 0.40, 0.90), max(-t, 0.0));
    let lit = 0.6 + 0.4 * max(dot(n, v), 0.0);
    return vec4f(c * lit, 1.0);
}

fn shade(in: Shaded) -> vec4f {
    let n = normalize(in.n);
    let v = normalize(g.eye.xyz - in.p);
    if g.analysis.x > 0.5 && g.analysis.x < 1.5 {
        return zebra(n, v);
    }
    if g.analysis.x > 1.5 && g.analysis.x < 2.5 {
        return draft_colour(n, v);
    }
    let nv = max(dot(n, v), 0.0);
    var base = in.tint.rgb;
    let look = look_of(in.tint.a);
    let metal = look.metal;
    if g.style.x > 2.5 {
        return illustrate(n, v, base);
    }
    if g.style.x > 1.5 {
        // monochrome: the part's lightness only, kept off black and white
        base = vec3f(0.18 + 0.62 * dot(base, vec3f(0.2126, 0.7152, 0.0722)) / 0.6);
    }
    if g.style.x > 0.5 && g.style.x < 1.5 {
        return realistic(n, v, base, look, in.p);
    }
    // the lighting style's key and fill, the room's light from above; objects' shadows fall where
    // the sun reaches, so a face turned from it keeps the eye's key
    let to_sun = smoothstep(0.0, 0.25, dot(n, normalize(g.sun_dir.xyz)));
    let lit = mix(1.0, object_light(in.p, n), to_sun);
    let key = light_dir(g.key_dir, v);
    let fill = light_dir(g.fill_dir, v);
    let nl = max(dot(n, key), 0.0) * g.key_col.w * lit;
    let nf = max(dot(n, fill), 0.0) * g.fill_col.w;
    let room = mix(g.room_low.rgb, g.room_high.rgb, n.z * 0.5 + 0.5);
    let diffuse = base * (1.0 - metal) * (room * mix(1.0, 0.8, 1.0 - lit) + nl * g.key_col.rgb + nf * g.fill_col.rgb);
    // Schlick's Fresnel, a Blinn lobe for the key, the studio for the rest
    let f0 = mix(vec3f(0.04), base, metal);
    let fresnel = f0 + (vec3f(1.0) - f0) * pow(1.0 - nv, 5.0);
    let h = normalize(key + v);
    let lobe = pow(max(dot(n, h), 0.0), mix(g.room_high.w, g.room_high.w * 2.25, metal)) * mix(0.18, 0.55, metal) * lit;
    let spec = (fresnel * studio(reflect(-v, n)) * mix(0.35, 0.95, metal) + lobe * f0 * 2.0 * g.key_col.rgb) * g.room_low.w;
    return vec4f(diffuse + spec, 1.0);
}

// a light's direction toward it: in the eye's frame (right, up, back toward the eye) or the world's
fn light_dir(d: vec4f, v: vec3f) -> vec3f {
    if d.w > 0.5 {
        return normalize(g.right.xyz * d.x + g.up.xyz * d.y + v * d.z);
    }
    return normalize(d.xyz);
}

// how much of the sun reaches this point: 1 unless objects' shadows are on and something's between
fn object_light(p: vec3f, n: vec3f) -> f32 {
    if g.ground.z < 0.5 {
        return 1.0;
    }
    // pushed out along its normal by about a texel of the sun's view, so a face doesn't shade itself
    let texel = g.image.w;
    let q = g.light_vp * vec4f(p + n * texel * 1.5, 1.0);
    let uv = vec2f(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) || q.z > 1.0 {
        return 1.0;
    }
    var sum = 0.0;
    for (var k = 0; k < 4; k += 1) {
        let o = (vec2f(f32(k % 2), f32(k / 2)) - 0.5) / 2048.0;
        sum += textureSampleCompareLevel(sun_map, sun_compare, uv + o, q.z - 0.0015);
    }
    return sum / 4.0;
}

@group(1) @binding(2) var sun_map: texture_depth_2d;
@group(1) @binding(3) var sun_compare: sampler_comparison;

// a photo studio: softboxes overhead and to the sides, a bright horizon, a grey floor
fn studio_sharp(r: vec3f) -> vec3f {
    let up = smoothstep(-0.02, 0.02, r.z);
    let sky = mix(g.sky_low.rgb, g.sky_high.rgb, smoothstep(0.1, 0.9, r.z));
    let floor = mix(g.ground_low.rgb, g.ground_high.rgb, smoothstep(-1.0, 0.0, r.z));
    let horizon = smoothstep(0.12, 0.0, abs(r.z - 0.05)) * g.env_lights.x;
    // two long softboxes, either side, and one overhead
    let side = smoothstep(0.80, 0.92, abs(r.x)) * smoothstep(0.0, 0.25, r.z) * g.env_lights.y;
    let top = smoothstep(0.93, 0.98, r.z) * g.env_lights.z;
    // a studio's lit grid: lines of light across the upper sky
    let cell = fract(vec2f(atan2(r.y, r.x) * 3.8197, r.z * 6.0));
    let lines = 1.0 - smoothstep(0.0, 0.06, min(min(cell.x, 1.0 - cell.x), min(cell.y, 1.0 - cell.y)));
    let grid = lines * smoothstep(0.05, 0.3, r.z) * g.env_lights.w;
    // the sun itself, as a reflection sees it
    let sun = pow(max(dot(r, normalize(g.sun_dir.xyz)), 0.0), 400.0) * g.sun_dir.w * 4.0;
    return mix(floor, sky, up) + horizon + side + top + grid + sun * g.sun_col.rgb;
}

// ACES's filmic curve (Narkowicz's fit): highlights roll off instead of clipping
fn filmic(x: vec3f) -> vec3f {
    return saturate((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14));
}

// the studio as a rough surface sees it: its floor, sky and lights spread over the lobe
fn studio_blurred(r: vec3f) -> vec3f {
    let sky = mix(g.sky_low.rgb, g.sky_high.rgb, smoothstep(-0.2, 1.0, r.z));
    let floor = mix(g.ground_low.rgb, g.ground_high.rgb, 0.6);
    let lights = (0.25 * g.env_lights.x + 0.18 * g.env_lights.y + 0.12 * g.env_lights.z) * smoothstep(-0.3, 0.6, r.z);
    return mix(floor, sky, smoothstep(-0.45, 0.45, r.z)) + lights;
}

// Karis's analytic fit to the split-sum's environment BRDF (Karis 2014, "Physically Based Shading
// on Mobile"): what of F0 and of white a GGX lobe of this roughness reflects at this angle
fn env_brdf(f0: vec3f, rough: f32, nv: f32) -> vec3f {
    let c0 = vec4f(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4f(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    let ab = vec2f(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

fn realistic(n: vec3f, v: vec3f, base: vec3f, look: Look, p: vec3f) -> vec4f {
    let metal = look.metal;
    let nv = max(dot(n, v), 1e-3);
    // the environment's sun, as the floor's shadow has it
    let sun = normalize(g.sun_dir.xyz);
    let nl = max(dot(n, sun), 0.0) * object_light(p, n);
    let sky = mix(g.ground_high.rgb * 0.5, mix(g.sky_low.rgb, g.sky_high.rgb, 0.5), n.z * 0.5 + 0.5);
    // a fill from the eye's side so nothing goes flat black
    let fill = max(dot(n, v), 0.0) * 0.25;
    let diffuse = base * (1.0 - metal) * (sky * 0.6 + nl * g.sun_col.rgb * g.sun_dir.w + fill);
    // GGX for the sun
    let given = look.rough >= 0.0;
    let rough = select(mix(0.38, 0.22, metal), max(look.rough, 0.03), given);
    let a2 = rough * rough * rough * rough;
    let h = normalize(sun + v);
    let nh = max(dot(n, h), 0.0);
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let ggx = a2 / (3.14159 * d * d);
    let f0 = mix(vec3f(0.04), base, metal);
    var spec: vec3f;
    let rr = reflect(-v, n);
    if given {
        // the appearance's own roughness: the studio sharp or spread, weighted by the split sum
        let env = mix(studio_sharp(rr), studio_blurred(rr), smoothstep(0.05, 0.6, rough));
        spec = env_brdf(f0, rough, nv) * env + f0 * ggx * nl * 0.25;
        if look.coat > 0.0 {
            let fc = 0.04 + 0.96 * pow(1.0 - nv, 5.0);
            spec = spec * (1.0 - fc) + fc * studio_sharp(rr);
        }
    } else {
        // Schlick's Fresnel on the studio's reflection
        let fresnel = f0 + (vec3f(1.0) - f0) * pow(1.0 - nv, 5.0);
        let env = studio_sharp(rr);
        spec = fresnel * env * mix(0.45, 1.0, metal) + f0 * ggx * nl * 0.25;
    }
    return vec4f(filmic((diffuse + spec) * g.sun_col.w), 1.0);
}

// three flat bands of light, a highlight, and the part's colour kept bright
fn illustrate(n: vec3f, v: vec3f, base: vec3f) -> vec4f {
    let key = normalize(v + normalize(g.up.xyz * 0.8 + g.right.xyz * 0.4));
    let nl = dot(n, key);
    let band = select(select(0.55, 0.78, nl > 0.35), 1.0, nl > 0.8);
    let paper = mix(base, vec3f(1.0), 0.25);
    let shine = select(0.0, 0.25, dot(reflect(-key, n), v) > 0.96);
    return vec4f(paper * band + shine, 1.0);
}

@fragment
fn surface_fs(in: Shaded) -> @location(0) vec4f {
    // derivatives here, where every fragment of a face runs them alike
    let k = curvature(in);
    if g.analysis.x > 2.5 {
        return k;
    }
    return shade(in);
}

// A decal (decal.rs): its faces' very triangles again, at the depth the surface drew them, shaded
// as the surface with the image's colour laid into the base colour. Each record: origin (w the
// map: 0 planar, 1 cylinder), x (w radius), y (w the centre's angle), z (w its height), size and
// the turn's cos, sin, then opacity, mirror, layer. A look (look.rs) adds its paint (linear
// colour, w 1 when it paints) and material (metal, roughness, coat, each -1 kept; w its flags:
// 1 repeats, 2 has an image, 4 a look). Map 2 is a sphere's, 3 box (triplanar).
struct Decal {
    o: vec4f,
    x: vec4f,
    y: vec4f,
    z: vec4f,
    size: vec4f,
    look: vec4f,
    paint: vec4f,
    mat: vec4f,
}
struct Decals {
    d: array<Decal, 16>,
}
@group(3) @binding(0) var<uniform> decals: Decals;
@group(3) @binding(1) var decal_image: texture_2d_array<f32>;
@group(3) @binding(2) var decal_smooth: sampler;

struct DecalShaded {
    @invariant @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) tint: vec4f,
    // in the part's own frame, where the records are
    @location(3) local: vec3f,
    @location(4) local_n: vec3f,
    @location(5) @interpolate(flat) decal: u32,
}

@vertex
fn decal_vs(@location(0) p: vec3f, @location(1) n: vec2f, @location(2) at: u32, @location(3) decal: u32) -> DecalShaded {
    let pl = placements[at];
    let w = place(pl, p);
    let ln = unoct(n);
    return DecalShaded(g.view_proj * vec4f(w, 1.0), w, turn(pl, ln), tints[at], p, ln, decal);
}

// where on the image a point of the part is: (0, 0) top left, (1, 1) bottom right
fn decal_uv(d: Decal, p: vec3f) -> vec2f {
    let q = p - d.o.xyz;
    var s = dot(q, d.x.xyz);
    var t = dot(q, d.y.xyz);
    if d.o.w > 1.5 && d.o.w < 2.5 {
        // a sphere's longitude and latitude, times its radius
        let h = dot(q, d.z.xyz);
        let lon = atan2(t, s);
        t = atan2(h, length(vec2f(s, t))) * d.x.w;
        s = lon * d.x.w;
    } else if d.o.w > 0.5 && d.o.w < 1.5 {
        var a = atan2(t, s) - d.y.w;
        a = a - 6.2831853 * round(a / 6.2831853);
        s = a * d.x.w;
        t = dot(q, d.z.xyz) - d.z.w;
    }
    let c = d.size.z;
    let sn = d.size.w;
    let rs = c * s + sn * t;
    let rt = -sn * s + c * t;
    var u = rs / d.size.x + 0.5;
    let v = 0.5 - rt / d.size.y;
    if d.look.y > 0.5 {
        u = 1.0 - u;
    }
    return vec2f(u, v);
}

// a repeating image at uv, filtered by the unwrapped uv's footprint (no seam at the repeat)
fn tiled(uv: vec2f, layer: i32) -> vec4f {
    return textureSampleGrad(decal_image, decal_smooth, fract(uv), layer, dpdx(uv), dpdy(uv));
}

// a record's image where p (normal n) is: a decal's clipped, a look's repeated, a box map's
// three planes blended by the normal. Every sample is taken (their derivatives need every pixel of
// the quad); the record's map picks.
fn record_image(d: Decal, p: vec3f, n: vec3f) -> vec4f {
    let layer = i32(d.look.z);
    let uv = decal_uv(d, p);
    let once = textureSample(decal_image, decal_smooth, uv, layer);
    let tile = tiled(uv, layer);
    let sc = max(d.size.x, 1e-6);
    let bx = tiled(p.yz / sc, layer);
    let by = tiled(p.xz / sc, layer);
    let bz = tiled(p.xy / sc, layer);
    let flags = u32(round(d.mat.w));
    if d.o.w > 2.5 {
        var wt = pow(abs(n), vec3f(4.0));
        wt = wt / max(wt.x + wt.y + wt.z, 1e-6);
        return bx * wt.x + by * wt.y + bz * wt.z;
    }
    if (flags & 1u) != 0u {
        return tile;
    }
    return once;
}

// a look's colour and material on a tint: its paint for the base (times its image), its metal,
// roughness and coat where it gives them. A tint with no roughness and a look giving none keeps
// the old metalness-only w.
fn painted(d: Decal, tint: vec4f, c: vec4f) -> vec4f {
    let flags = u32(round(d.mat.w));
    var base = tint.rgb;
    if d.paint.w > 0.5 {
        base = d.paint.rgb;
    }
    if (flags & 2u) != 0u {
        base = base * c.rgb;
    }
    let cur = look_of(tint.a);
    let metal = select(cur.metal, d.mat.x, d.mat.x >= 0.0);
    let coat = select(cur.coat, d.mat.z, d.mat.z >= 0.0);
    let rough = select(cur.rough, d.mat.y, d.mat.y >= 0.0);
    if rough < 0.0 && coat < 0.5 {
        return vec4f(base, metal);
    }
    let r = select(rough, 0.5, rough < 0.0);
    let w = 2.0 + round(metal) + 2.0 * round(coat) + 4.0 * round(clamp(r, 0.0, 1.0) * 1000.0);
    return vec4f(base, w);
}

@fragment
fn decal_fs(in: DecalShaded) -> @location(0) vec4f {
    let d = decals.d[in.decal & 255u];
    let under = in.decal >> 8u;
    let u = decals.d[max(under, 1u) - 1u];
    // sampled before any branch: the derivatives need every pixel of the quad
    let c = record_image(d, in.local, in.local_n);
    let cu = record_image(u, in.local, in.local_n);
    let uv = decal_uv(d, in.local);
    let flags = u32(round(d.mat.w));
    if cut_away(in.p) {
        discard;
    }
    // a look: its whole faces, painted
    if (flags & 4u) != 0u {
        return shade(Shaded(in.clip, in.p, in.n, painted(d, in.tint, c)));
    }
    // a decal over a look: the look's paint beneath its ink
    var tint = in.tint;
    if under > 0u {
        tint = painted(u, in.tint, cu);
    }
    var a = c.a * d.look.x;
    let off = uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0;
    // a planar decal lies only on what faces its way
    let away = d.o.w < 0.5 && dot(in.local_n, d.z.xyz) <= 0.0;
    if off || away || a < 0.5 / 255.0 {
        discard;
    }
    // ink is no metal: the image's share of the base is a dielectric's
    var w = tint.a;
    if w < 2.0 {
        w = w * (1.0 - a);
    } else if a > 0.5 {
        let k = u32(round(w - 2.0));
        if (k & 1u) == 1u {
            w = w - 1.0;
        }
    }
    let base = mix(tint.rgb, c.rgb, a);
    return shade(Shaded(in.clip, in.p, in.n, vec4f(base, w)));
}

fn plus(pl: vec4f, p: vec3f) -> bool {
    return dot(pl.xyz, p) + pl.w > 0.0;
}

fn cut_away(p: vec3f) -> bool {
    let a = plus(g.section, p);
    if g.section_mode.x < 0.5 {
        return a;
    }
    let b = plus(g.section2, p);
    if g.section_mode.x < 1.5 {
        return a && b;
    }
    return a || b;
}

// where along the ray from the eye (0) to p (1) one plane's plus side is: lo..hi, empty if lo > hi
fn span_on(pl: vec4f, p: vec3f) -> vec2f {
    let se = dot(pl.xyz, g.eye.xyz) + pl.w;
    let sp = dot(pl.xyz, p) + pl.w;
    let t = se / (se - sp);
    if se > 0.0 && sp > 0.0 {
        return vec2f(0.0, 1.0);
    }
    if se > 0.0 {
        return vec2f(0.0, t);
    }
    if sp > 0.0 {
        return vec2f(t, 1.0);
    }
    return vec2f(1.0, 0.0);
}

@fragment
fn surface_cut_fs(in: Shaded) -> @location(0) vec4f {
    if cut_away(in.p) {
        discard;
    }
    return shade(in);
}

// faces that only hide (a wireframe's, an end section's): their depth, nothing shaded
@fragment
fn surface_depth_fs(in: Shaded) -> @location(0) vec4f {
    if cut_away(in.p) {
        discard;
    }
    return vec4f(0.0);
}

// the inside of a cut part, seen through the cut: the ray to it crosses the plane where the cut
// face is, so it colours itself as that, hatched with lines a steady size on screen. It stays at
// its own depth: only a surface in front of it can be seen instead, and then the cut isn't there.
@fragment
fn cap_fs(in: Shaded) -> @location(0) vec4f {
    if cut_away(in.p) {
        discard;
    }
    // the last place the ray to it leaves what's cut away, and the plane it leaves by
    let a = span_on(g.section, in.p);
    var t = select(-1.0, a.y, a.x <= a.y);
    var n = g.section.xyz;
    if g.section_mode.x > 0.5 {
        let b = span_on(g.section2, in.p);
        let b_ok = b.x <= b.y;
        if g.section_mode.x < 1.5 {
            // both: where both hold, its far end
            let lo = max(a.x, b.x);
            let hi = min(a.y, b.y);
            t = select(-1.0, hi, a.x <= a.y && b_ok && lo <= hi);
            if b.y < a.y {
                n = g.section2.xyz;
            }
        } else if b_ok && b.y > t {
            t = b.y;
            n = g.section2.xyz;
        }
    }
    if t <= 0.0 || t >= 1.0 {
        discard;
    }
    let ray = in.p - g.eye.xyz;
    let q = g.eye.xyz + ray * t;
    let px_mm = dot(g.forward.xyz, q - g.eye.xyz) * g.ao.y * g.px.y;
    let spacing = pow(2.0, ceil(log2(px_mm * 9.0)));
    let side = select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(n.x) > 0.5);
    let u = normalize(cross(n, side));
    let v = cross(n, u);
    let stripe = fract((dot(q, u) + dot(q, v)) / spacing);
    let line = 1.0 - smoothstep(0.0, 0.16, min(stripe, 1.0 - stripe));
    // the cut face bold against the part's own surfaces: the part's tint pulled to a warm red
    let cap = mix(in.tint.rgb, vec3f(0.86, 0.30, 0.18), 0.55);
    return vec4f(mix(cap, vec3f(0.10, 0.05, 0.04), line * 0.7), 1.0);
}

// behind everything, by g.back.w: 0 one colour, 1 a gradient down the window, 2 an image (the
// gradient where it doesn't reach); and with g.ground.x, a floor under the part, fading to the
// background far off, with the contact shadow under it if g.ground.w
// whether the background has a picture: its own pipelines, so without one none of it is there
override BACK_IMAGE: bool = false;

@fragment
fn back_fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    var sky = g.back.rgb;
    if g.back.w > 0.5 {
        let v = clamp(at.y * g.px.y * 0.5, 0.0, 1.0);
        sky = mix(g.back.rgb, g.back_low.rgb, v * v * (3.0 - 2.0 * v));
    }
    if BACK_IMAGE && g.back.w > 1.5 {
        let view = 2.0 / g.px.xy;
        let img = max(g.image.yz, vec2f(1.0));
        var uv = at.xy / view;
        if g.image.x > 1.5 {
            uv = (at.xy - (view - img) * 0.5) / img;
        } else if g.image.x > 0.5 {
            uv = at.xy / img;
        }
        let tiled = g.image.x > 0.5 && g.image.x < 1.5;
        let inside = tiled || (all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0)));
        if inside {
            sky = textureSampleLevel(back_image, back_smooth, uv, 0.0).rgb;
        }
    }
    if g.ground.x < 0.5 {
        return vec4f(sky, 1.0);
    }
    // the ray through this pixel, from the eye, onto the floor
    let ndc = vec2f(at.x * g.px.x - 1.0, 1.0 - at.y * g.px.y);
    let d = g.forward.xyz + ndc.x * g.ao.x * g.right.xyz + ndc.y * g.ao.y * g.up.xyz;
    let ground = g.back_low.w;
    let eye = g.eye.xyz;
    if eye.z <= ground || d.z >= -1e-6 {
        return vec4f(sky, 1.0);
    }
    let p = eye + d * ((ground - eye.z) / d.z);
    let half = max(g.footprint.zw, vec2f(1e-3));
    let reach = max(length(half), 1e-3);
    let off = abs(p.xy - g.footprint.xy) - half;
    let out = length(max(off, vec2f(0.0))) + min(max(off.x, off.y), 0.0);
    let shadow = 0.42 * exp(-pow(max(out, 0.0) / (0.35 * reach), 2.0)) * select(1.0, 1.15, out < 0.0) * g.ground.w;
    let floor = g.floor.rgb * (1.0 - min(shadow, 0.5));
    // far off and at a grazing look the floor is the background
    let far = smoothstep(2.5 * reach, 9.0 * reach, length(p.xy - g.footprint.xy));
    let graze = smoothstep(0.02, 0.12, -normalize(d).z);
    return vec4f(mix(sky, floor, (1.0 - far) * graze), 1.0);
}

@group(2) @binding(0) var back_image: texture_2d<f32>;
@group(2) @binding(1) var back_smooth: sampler;

// the parts mirrored in the ground plane, fading with their depth under it
struct Mirrored {
    @invariant @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) tint: vec4f,
    // how far under the floor, of the shown size
    @location(3) under: f32,
}

@vertex
fn reflect_vs(@location(0) p: vec3f, @location(1) n: vec2f, @location(2) at: u32) -> Mirrored {
    let pl = placements[at];
    let w = place(pl, p);
    let nw = turn(pl, unoct(n));
    let ground = g.back_low.w;
    let m = vec3f(w.xy, 2.0 * ground - w.z);
    let reach = max(length(g.footprint.zw), 1e-3);
    return Mirrored(g.view_proj * vec4f(m, 1.0), w, nw, tints[at], (w.z - ground) / reach);
}

@fragment
fn reflect_fs(in: Mirrored) -> @location(0) vec4f {
    // lit as the part itself is, from where the eye sees it mirrored
    let lit = shade(Shaded(in.clip, in.p, in.n, in.tint));
    let fade = g.ground.y * (1.0 - smoothstep(0.0, 0.45, in.under));
    return vec4f(lit.rgb, fade);
}

struct Line {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec3f,
    // how far across the line, in pixels from its middle
    @location(1) across: f32,
}

// where a line's corner goes: along it, across it
const CORNERS = array<vec2f, 6>(
    vec2f(0.0, -1.0), vec2f(1.0, -1.0), vec2f(0.0, 1.0),
    vec2f(0.0, 1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0),
);
// nearer than the surface it lies on by this share of its distance, at the ordinary lens (a long
// lens's part is a smaller share of its distance: g.eye.w scales these), and no less than f32 can hold
const LIFT = 3e-4;
const LIFT_MIN = 3e-7;
// somewhere nothing draws
const NOWHERE = vec4f(0.0, 0.0, -1.0, 1.0);
// lines fade over this many pixels at their sides, past their width
const FEATHER = 0.75;
// a segment is four vertices (lines are drawn with a shared index pattern, so each is shaded once)
const LINE_CORNERS = array<vec2f, 4>(vec2f(0.0, -1.0), vec2f(1.0, -1.0), vec2f(0.0, 1.0), vec2f(1.0, 1.0));

fn signed_pair(w: u32) -> vec2f {
    return vec2f(f32(i32(w << 16u) >> 16u), f32(i32(w) >> 16u)) / 32767.0;
}

// whether segment k's end (or start) is where the next (or last) segment starts (or ends), turning
// by less than about 45 degrees (JOIN_COS): a point inside one edge's polyline, not a corner between edges
const JOIN_COS = 0.7;
fn joined(k: u32, at_end: bool) -> bool {
    let n = arrayLength(&segments) / 2u;
    if (at_end && k + 1u >= n) || (!at_end && k == 0u) {
        return false;
    }
    let other = select(k - 1u, k + 1u, at_end);
    let a = bitcast<vec3f>(segments[k * 2u].xyz);
    let b = bitcast<vec3f>(segments[k * 2u + 1u].xyz);
    let oa = bitcast<vec3f>(segments[other * 2u].xyz);
    let ob = bitcast<vec3f>(segments[other * 2u + 1u].xyz);
    let meets = select(all(oa == b), all(ob == a), !at_end);
    let way = b - a;
    let other_way = ob - oa;
    let lens = length(way) * length(other_way);
    return meets && lens > 0.0 && dot(way, other_way) > JOIN_COS * lens;
}

// a segment's corner in clip space, half_px wide either side; `join`: no cap where the polyline
// goes on (drawn lines blend, so caps would bead); the pick keeps every cap, as it always had
fn line_corner(vi: u32, pl: Placement, half_px: f32) -> vec4f {
    return line_corner_joined(vi, pl, half_px, true);
}

fn line_corner_joined(vi: u32, pl: Placement, half_px: f32, join: bool) -> vec4f {
    let s0 = segments[vi / 4u * 2u];
    let s1 = segments[vi / 4u * 2u + 1u];
    var a = g.view_proj * vec4f(place(pl, bitcast<vec3f>(s0.xyz)), 1.0);
    var b = g.view_proj * vec4f(place(pl, bitcast<vec3f>(s1.xyz)), 1.0);
    // cut at the near plane: clip z is the near distance
    let near = a.z;
    if a.w < near && b.w < near {
        return NOWHERE;
    }
    if a.w < near {
        a = mix(a, b, (near - a.w) / (b.w - a.w));
    } else if b.w < near {
        b = mix(b, a, (near - b.w) / (a.w - b.w));
    }
    let to_px = 1.0 / g.px.xy;
    let d = b.xy / b.w * to_px - a.xy / a.w * to_px;
    let len = length(d);
    if len < 1e-4 {
        return NOWHERE;
    }
    let along = d / len;
    let across = vec2f(-along.y, along.x);
    let c = LINE_CORNERS[vi % 4u];
    let end = select(a, b, c.x > 0.5);
    // an end runs on past its point to cover the corner, unless the polyline goes on from it: then
    // the next segment starts there, and two ends over each other would blend twice, a dark bead
    // at every point of a curve
    let cap = select(1.0, 0.0, join && joined(vi / 4u, c.x > 0.5));
    let off = (along * (c.x * 2.0 - 1.0) * cap + across * c.y) * half_px * g.px.xy;
    return vec4f(end.xy + off * end.w, end.z * (1.0 + max(LIFT * g.eye.w, LIFT_MIN)), end.w);
}

// where in the world a segment's corner is, to the end its corner is at
fn line_end_at(vi: u32, pl: Placement) -> vec3f {
    let end = segments[vi / 4u * 2u + u32(LINE_CORNERS[vi % 4u].x > 0.5)];
    return place(pl, bitcast<vec3f>(end.xyz));
}

// a line's colour: ink on shaded parts, the part's own in a wireframe (pushed off the
// background); a B-rep edge between faces that meet smoothly lighter
fn line_colour(at: u32, soft: bool) -> vec3f {
    if g.style.y < 0.5 {
        return select(vec3f(0.05, 0.06, 0.08), vec3f(0.30, 0.32, 0.35), soft);
    }
    let back_light = dot(g.back.rgb, vec3f(0.2126, 0.7152, 0.0722)) > 0.25;
    let tint = tints[at].rgb;
    let c = select(mix(tint, vec3f(0.85), 0.35), tint * 0.3, back_light);
    return select(c, mix(c, g.back.rgb, 0.35), soft);
}

// a segment's colour, or none if it's a silhouette candidate that isn't one from here
fn segment_colour(vi: u32, at: u32, pl: Placement) -> vec4f {
    let s0 = segments[vi / 4u * 2u];
    let s1 = segments[vi / 4u * 2u + 1u];
    if (s0.w & 0xffffu) == 0x8000u {
        return vec4f(line_colour(at, (s1.w & 0xffffu) != 0u), 1.0);
    }
    let v = g.eye.xyz - place(pl, bitcast<vec3f>(s0.xyz));
    let front_a = dot(turn(pl, unoct(signed_pair(s0.w))), v);
    let front_b = dot(turn(pl, unoct(signed_pair(s1.w))), v);
    return vec4f(line_colour(at, false), select(1.0, 0.0, front_a * front_b > 0.0));
}

fn line_at(vi: u32, at: u32) -> Line {
    let pl = placements[at];
    let c = segment_colour(vi, at, pl);
    if c.a == 0.0 {
        return Line(NOWHERE, c.rgb, 0.0);
    }
    let half_px = g.style.w + FEATHER;
    return Line(line_corner(vi, pl, half_px), c.rgb, LINE_CORNERS[vi % 4u].y * half_px);
}

@vertex
fn line_vs(@builtin(vertex_index) vi: u32, @location(0) at: u32) -> Line {
    return line_at(vi, at);
}

struct CutLine {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec3f,
    @location(1) across: f32,
    @location(2) p: vec3f,
}

@vertex
fn line_cut_vs(@builtin(vertex_index) vi: u32, @location(0) at: u32) -> CutLine {
    let l = line_at(vi, at);
    return CutLine(l.clip, l.colour, l.across, line_end_at(vi, placements[at]));
}

@fragment
fn line_cut_fs(in: CutLine) -> @location(0) vec4f {
    if cut_away(in.p) {
        discard;
    }
    let half_px = g.style.w + FEATHER;
    return vec4f(in.colour, saturate((half_px - abs(in.across)) / FEATHER));
}

@fragment
fn line_fs(in: Line) -> @location(0) vec4f {
    let half_px = g.style.w + FEATHER;
    return vec4f(in.colour, saturate((half_px - abs(in.across)) / FEATHER));
}

// the numbers overlay: a strip of 3x5 glyphs at the top left, scaled up
const SCALE = 3.0;
const HUD_COLUMNS = 85.0;
const GLYPHS = array<u32, 40>(
    0x7B6Fu, 0x749Au, 0x73E7u, 0x79E7u, 0x49EDu, 0x79CFu, 0x7BCFu, 0x24A7u, 0x7BEFu, 0x79EFu,
    0x5BEAu, 0x3AEBu, 0x624Eu, 0x3B6Bu, 0x72CFu, 0x12CFu, 0x6B4Eu, 0x5BEDu, 0x7497u, 0x2B24u,
    0x5AEDu, 0x7249u, 0x5BFDu, 0x5B6Bu, 0x2B6Au, 0x12EBu, 0x676Au, 0x5AEBu, 0x388Eu, 0x2497u,
    0x7B6Du, 0x2B6Du, 0x5FEDu, 0x5AADu, 0x24ADu, 0x72A7u, 0x2000u, 0x0000u, 0x12A4u, 0x0410u,
);

@vertex
fn hud_vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4f {
    let c = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(c[vi], 0.0, 1.0);
}

@fragment
fn hud_fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p0 = (at.xy - vec2f(8.0, 8.0)) / SCALE;
    if p0.x < 0.0 || p0.y < -1.0 || p0.y >= 20.0 || p0.x >= 4.0 * HUD_COLUMNS {
        discard;
    }
    // rows of text, seven units apart
    let row = u32(p0.y + 1.0) / 7u;
    let p = vec2f(p0.x, p0.y - f32(row) * 7.0);
    let cell = row * u32(HUD_COLUMNS) + u32(p.x) / 4u;
    let code = (g.text[cell / 16u][cell / 4u % 4u] >> (cell % 4u * 8u)) & 0xffu;
    if code == 255u {
        discard;
    }
    if p.y < 0.0 || p.y >= 5.0 {
        return vec4f(0.0, 0.0, 0.0, 0.6);
    }
    let x = u32(p.x) % 4u;
    if x < 3u && ((GLYPHS[code] >> (u32(p.y) * 3u + x)) & 1u) == 1u {
        return vec4f(1.0, 1.0, 1.0, 1.0);
    }
    return vec4f(0.0, 0.0, 0.0, 0.6);
}

// what's under the cursor: a few pixels' worth of the same geometry, with who drew each pixel:
// the placement + 1, and a face number, or for a B-rep edge a segment's with the top bit set
struct Picked {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) id: vec2u,
    @location(1) p: vec3f,
}

@vertex
fn surface_pick_vs(@location(0) p: vec3f, @location(2) at: u32, @location(3) face: u32) -> Picked {
    let w = place(placements[at], p);
    return Picked(g.view_proj * vec4f(w, 1.0), vec2u(at + 1u, face), w);
}

@vertex
fn line_pick_vs(@builtin(vertex_index) vi: u32, @location(0) at: u32) -> Picked {
    let pl = placements[at];
    return Picked(line_corner_joined(vi, pl, g.px.z, false), vec2u(at + 1u, (vi / 4u) | 0x80000000u), line_end_at(vi, pl));
}

@fragment
fn pick_fs(in: Picked) -> @location(0) vec2u {
    if cut_away(in.p) {
        discard;
    }
    return in.id;
}

// a picked entity drawn again on top; the top bit of a placement's number says selected
const HOVER = vec4f(0.20, 0.50, 0.95, 0.40);
// the theme's focus amber, in linear
const CHOSEN = vec4f(0.745, 0.361, 0.011, 0.45);
// Measure's second selection, as Inventor's sets each have their own
const SECOND = vec4f(0.10, 0.62, 0.42, 0.45);
const SELECTED_BIT = 0x80000000u;
// Measure's second selection
const SECOND_BIT = 0x40000000u;
const WARN_BIT = 0x20000000u;
// the border of a face the view could not draw: the shell's warning amber (E0A030)
const WARN = vec4f(0.745, 0.353, 0.024, 1.0);
const PLACE_BITS = 0x1fffffffu;
// just nearer than the same triangles drawn before, so it wins without fighting
const MARK_LIFT = 1e-5;
const MARK_LIFT_MIN = 1.5e-7;

struct Mark {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
}

fn mark_colour(at: u32) -> vec4f {
    if (at & WARN_BIT) != 0u {
        return WARN;
    }
    if (at & SECOND_BIT) != 0u {
        return SECOND;
    }
    // the colour scheme's hover and chosen
    return select(vec4f(g.hover.rgb, HOVER.a), vec4f(g.chosen.rgb, CHOSEN.a), (at & SELECTED_BIT) != 0u);
}

struct ExactMark {
    @invariant @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
}

// the very triangles the surface drew, at the very depth: the fill can't fight it
@vertex
fn face_mark_exact_vs(@location(0) p: vec3f, @location(2) at: u32) -> ExactMark {
    let w = place(placements[at & PLACE_BITS], p);
    return ExactMark(g.view_proj * vec4f(w, 1.0), mark_colour(at));
}

// a face in a colour of its own (a list the frame gives), on the surface's very triangles
@vertex
fn face_colour_vs(@location(0) p: vec3f, @location(2) at: u32, @location(3) c: vec4f) -> ExactMark {
    let w = place(placements[at & PLACE_BITS], p);
    return ExactMark(g.view_proj * vec4f(w, 1.0), c);
}

@fragment
fn exact_mark_fs(in: ExactMark) -> @location(0) vec4f {
    return in.colour;
}

@vertex
fn face_mark_vs(@location(0) p: vec3f, @location(2) at: u32) -> Mark {
    let clip = g.view_proj * vec4f(place(placements[at & PLACE_BITS], p), 1.0);
    return Mark(vec4f(clip.xy, clip.z * (1.0 + max(MARK_LIFT * g.eye.w, MARK_LIFT_MIN)), clip.w), mark_colour(at));
}

@vertex
fn edge_mark_vs(@builtin(vertex_index) vi: u32, @location(0) at: u32) -> Mark {
    let colour = vec4f(mark_colour(at).rgb, 1.0);
    return Mark(line_corner(vi, placements[at & PLACE_BITS], g.px.w), colour);
}

// a dark band behind a marked edge, so it reads on anything
@vertex
fn edge_halo_vs(@builtin(vertex_index) vi: u32, @location(0) at: u32) -> Mark {
    return Mark(line_corner(vi, placements[at & PLACE_BITS], g.px.w * 2.5), vec4f(0.0, 0.0, 0.0, 0.75));
}

@fragment
fn mark_fs(in: Mark) -> @location(0) vec4f {
    return in.colour;
}

struct Dot {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
    @location(1) corner: vec2f,
}

@vertex
fn dot_vs(@builtin(vertex_index) vi: u32) -> Dot {
    let d = g.dots[vi / 6u];
    let c = CORNERS[vi % 6u];
    let corner = vec2f(c.x * 2.0 - 1.0, c.y);
    if d.w == 0.0 {
        return Dot(NOWHERE, vec4f(0.0), corner);
    }
    let clip = g.view_proj * vec4f(d.xyz, 1.0);
    let off = corner * 5.0 * g.px.xy;
    let colour = vec4f(mark_colour(select(0u, SELECTED_BIT, d.w > 1.5)).rgb, 1.0);
    return Dot(vec4f(clip.xy + off * clip.w, clip.z * LIFT * LIFT, clip.w), colour, corner);
}

@fragment
fn dot_fs(in: Dot) -> @location(0) vec4f {
    if dot(in.corner, in.corner) > 1.0 {
        discard;
    }
    return in.colour;
}

// the view cube: triangles in window pixels, built on the CPU (viewcube.rs)
struct CubeVert {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec4f,
}

@vertex
fn cube_vs(@location(0) px: vec2f, @location(1) colour: vec4f) -> CubeVert {
    return CubeVert(vec4f(px.x * g.px.x - 1.0, 1.0 - px.y * g.px.y, 0.5, 1.0), colour);
}

// world triangles, translucent: the origin's planes, axes and point
@vertex
fn world_vs(@location(0) p: vec3f, @location(1) colour: vec4f) -> CubeVert {
    let clip = g.view_proj * vec4f(p, 1.0);
    return CubeVert(vec4f(clip.xy, clip.z * (1.0 + max(LIFT * g.eye.w, LIFT_MIN)), clip.w), colour);
}

@fragment
fn cube_fs(in: CubeVert) -> @location(0) vec4f {
    return in.colour;
}

// ambient occlusion: how much of the hemisphere above each pixel its neighbours on screen hide,
// worked out at half size from the scene's depth, smoothed keeping to surfaces, then multiplied in
@group(1) @binding(0) var scene_depth: texture_depth_multisampled_2d;
@group(1) @binding(1) var ao_in: texture_2d<f32>;
const AO_SAMPLES = 8;
const AO_STRENGTH = 2.6;
// a fragment's own slope, not occlusion
const AO_BIAS = 0.12;
const AO_TILE = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);

// a pixel's point in view space: x right, y up, z ahead; z zero where nothing was drawn
fn view_at(px: vec2i) -> vec3f {
    let d = textureLoad(scene_depth, px, 0);
    if d <= 0.0 {
        return vec3f(0.0);
    }
    let z = g.ao.z / d;
    let clip = (vec2f(px) + 0.5) * g.px.xy - 1.0;
    return vec3f(clip.x * g.ao.x * z, -clip.y * g.ao.y * z, z);
}

// every other pixel's distance (the one occlusion's taps land on), read once from the
// multisampled depth: 0 where nothing was drawn
@fragment
fn ao_z_fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return vec4f(view_at(vec2i(at.xy) * 2).z, 0.0, 0.0, 1.0);
}

// view_at of pixel hp * 2, from that
fn view_half(hp: vec2i) -> vec3f {
    let z = textureLoad(ao_in, hp, 0).r;
    if z == 0.0 {
        return vec3f(0.0);
    }
    let clip = (vec2f(hp * 2) + 0.5) * g.px.xy - 1.0;
    return vec3f(clip.x * g.ao.x * z, -clip.y * g.ao.y * z, z);
}

@fragment
fn ao_fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let hp = vec2i(at.xy);
    let px = hp * 2;
    let p = view_half(hp);
    if p.z == 0.0 {
        return vec4f(1.0, 0.0, 0.0, 1.0);
    }
    // the surface's normal from the nearer neighbour either way, so an edge doesn't bend it
    let l = view_half(hp - vec2i(1, 0));
    let r = view_half(hp + vec2i(1, 0));
    let b = view_half(hp - vec2i(0, 1));
    let t = view_half(hp + vec2i(0, 1));
    let dx = select(r - p, p - l, abs(l.z - p.z) < abs(r.z - p.z) && l.z != 0.0);
    let dy = select(t - p, p - b, abs(b.z - p.z) < abs(t.z - p.z) && b.z != 0.0);
    var n = normalize(cross(dx, dy));
    if dot(n, p) > 0.0 {
        n = -n;
    }
    let reach = g.ao.w * p.z * g.ao.y * g.px.y;
    // a 4 x 4 tile of turns, which the smoothing below exactly averages out
    let tile = vec2u(at.xy) % 4u;
    let noise = f32(AO_TILE[tile.y * 4u + tile.x]) / 16.0 * 6.2831853;
    var hidden = 0.0;
    for (var i = 0; i < AO_SAMPLES; i += 1) {
        let u = (f32(i) + 0.5) / f32(AO_SAMPLES);
        let turn_by = f32(i) * 2.3999632 + noise;
        let off = vec2f(cos(turn_by), sin(turn_by)) * sqrt(u) * g.ao.w;
        let q = view_half((px + vec2i(off)) >> vec2u(1u));
        if q.z == 0.0 {
            continue;
        }
        let d = q - p;
        let far2 = dot(d, d);
        // what's near counts in full, then less, and nothing far enough off to be a halo
        let fall = saturate(2.0 - far2 / (reach * reach * 2.25));
        hidden += max(dot(d, n) / sqrt(far2 + 1e-6) - AO_BIAS, 0.0) * fall;
    }
    let ao = saturate(1.0 - AO_STRENGTH * hidden / f32(AO_SAMPLES));
    // the distance kept in units of the near plane's (its target is half floats, which end at
    // 65504: a parallel view stands a thousand radii off, so a part some tens of mm across was
    // past it in mm, the smoothing's weights went NaN and the part was drawn black)
    return vec4f(ao, p.z / g.ao.z, 0.0, 1.0);
}

// over the noise's 4 x 4 pattern, only from the same surface
@fragment
fn ao_blur_fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let px = vec2i(at.xy);
    let centre = textureLoad(ao_in, px, 0);
    if centre.g == 0.0 {
        return centre;
    }
    var sum = 0.0;
    var weight = 0.0;
    for (var y = -2; y < 2; y += 1) {
        for (var x = -2; x < 2; x += 1) {
            let s = textureLoad(ao_in, px + vec2i(x, y), 0);
            let w = max(1.0 - abs(s.g - centre.g) / (centre.g * 0.01), 0.0);
            sum += s.r * w;
            weight += w;
        }
    }
    return vec4f(sum / max(weight, 1e-4), centre.g, 0.0, 1.0);
}

// back to full size, from the half-size pixels on this pixel's own surface; blended by multiplying
@fragment
fn ao_apply_fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    if at.x >= g.cube_box.x && at.y >= g.cube_box.y && at.x < g.cube_box.z && at.y < g.cube_box.w {
        return vec4f(1.0);
    }
    let px = vec2i(at.xy);
    let d = textureLoad(scene_depth, px, 0);
    if d <= 0.0 {
        return vec4f(1.0);
    }
    // the distance as `ao_fs` keeps it: in units of the near plane's
    let z = 1.0 / d;
    let half_px = (at.xy - 1.0) * 0.5;
    let base = vec2i(floor(half_px));
    let f = half_px - floor(half_px);
    var sum = 0.0;
    var weight = 0.0;
    for (var y = 0; y < 2; y += 1) {
        for (var x = 0; x < 2; x += 1) {
            let s = textureLoad(ao_in, base + vec2i(x, y), 0);
            let bilinear = abs(1.0 - f32(x) - f.x) * abs(1.0 - f32(y) - f.y);
            let w = bilinear * max(1.0 - abs(s.g - z) / (z * 0.01), 0.001);
            sum += s.r * w;
            weight += w;
        }
    }
    return vec4f(vec3f(sum / max(weight, 1e-5)), 1.0);
}

// an edge behind the faces, drawn after them, dashed and faint. A fragment of it is hidden where
// the depth around it (a cross 2 pixels out) is all nearer: so along the face an edge bounds,
// where its width spills over that face, it isn't
struct HiddenLine {
    @builtin(position) clip: vec4f,
    @location(0) colour: vec3f,
    @location(1) across: f32,
    @location(2) p: vec3f,
    // the segment's direction on screen, in pixels
    @location(3) along: vec2f,
}

const DASH_PX = 5.0;
// a surface must be this much nearer (of its depth, at the ordinary lens: g.eye.w scales it, as
// LIFT) to hide an edge
const HIDDEN_BY = 1e-3;
const HIDDEN_BY_MIN = 1e-6;

@vertex
fn line_hidden_vs(@builtin(vertex_index) vi: u32, @location(0) at: u32) -> HiddenLine {
    let pl = placements[at];
    // a smooth edge behind is clutter, as Inventor leaves it out
    if (segments[vi / 4u * 2u + 1u].w & 0xffffu) != 0u {
        return HiddenLine(NOWHERE, vec3f(0.0), 0.0, vec3f(0.0), vec2f(1.0, 0.0));
    }
    let l = line_at(vi, at);
    let a = g.view_proj * vec4f(place(pl, bitcast<vec3f>(segments[vi / 4u * 2u].xyz)), 1.0);
    let b = g.view_proj * vec4f(place(pl, bitcast<vec3f>(segments[vi / 4u * 2u + 1u].xyz)), 1.0);
    let d = (b.xy / max(b.w, 1e-6) - a.xy / max(a.w, 1e-6)) / g.px.xy;
    let along = d / max(length(d), 1e-6);
    return HiddenLine(l.clip, l.colour, l.across, line_end_at(vi, pl), along);
}

@fragment
fn line_hidden_fs(in: HiddenLine) -> @location(0) vec4f {
    if cut_away(in.p) {
        discard;
    }
    let size = vec2i(textureDimensions(scene_depth)) - 1;
    let px = vec2i(in.clip.xy);
    let line = in.clip.z * (1.0 + max(HIDDEN_BY * g.eye.w, HIDDEN_BY_MIN));
    var nearest_open = 1e9;
    for (var k = 0; k < 5; k += 1) {
        let o = array<vec2i, 5>(vec2i(0, 0), vec2i(2, 0), vec2i(-2, 0), vec2i(0, 2), vec2i(0, -2))[k];
        let d = textureLoad(scene_depth, clamp(px + o, vec2i(0), size), 0);
        nearest_open = min(nearest_open, d);
    }
    // nearer is larger: hidden only if every surface around is nearer than the edge
    if nearest_open <= line {
        discard;
    }
    let dash = fract(dot(in.clip.xy, in.along) / (DASH_PX * 2.0));
    if dash > 0.6 {
        discard;
    }
    let half_px = g.style.w + FEATHER;
    let edge = saturate((half_px - abs(in.across)) / FEATHER);
    // on shaded faces a mid grey: ink would read as dirt where small holes lie behind
    let ink = select(in.colour, vec3f(0.30, 0.32, 0.36), g.style.y < 0.5);
    return vec4f(ink, edge * g.style.z);
}

// Realistic's floor shadow: the parts from straight above, darker the nearer the floor they are
struct Above {
    @builtin(position) clip: vec4f,
    @location(0) height: f32,
}


@vertex
fn shadow_vs(@location(0) p: vec3f, @location(1) n: vec2f, @location(2) at: u32) -> Above {
    let w = place(placements[at], p);
    let up = w.z - g.shadow_square.w;
    let s = normalize(g.sun_dir.xyz);
    let on_floor = vec3f(w.xy - s.xy / s.z * up, g.shadow_square.w);
    return Above(g.view_proj * vec4f(on_floor, 1.0), up / g.shadow_square.z);
}

@fragment
fn shadow_fs(in: Above) -> @location(0) vec4f {
    let dark = 1.0 - 0.7 * smoothstep(0.0, 0.8, in.height);
    return vec4f(dark, 0.0, 0.0, 1.0);
}

struct OnFloor {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
}

@vertex
fn floor_vs(@builtin(vertex_index) vi: u32) -> OnFloor {
    let c = CORNERS[vi % 6u];
    let p = vec3f(g.shadow_square.xy + vec2f(c.x * 2.0 - 1.0, c.y) * g.shadow_square.z, g.shadow_square.w);
    return OnFloor(g.view_proj * vec4f(p, 1.0), p);
}

@group(2) @binding(0) var shadow_map: texture_2d<f32>;
@group(2) @binding(1) var shadow_smooth: sampler;

// the floor's shadow softened, once each time it's drawn: a disc of taps, its reach a share of
// the floor, soft as under a big softbox
@fragment
fn shadow_soft_fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let uv = at.xy / vec2f(textureDimensions(shadow_map));
    var sum = 0.0;
    for (var i = 0; i < 16; i += 1) {
        let u = (f32(i) + 0.5) / 16.0;
        let turn_by = f32(i) * 2.3999632;
        let off = vec2f(cos(turn_by), sin(turn_by)) * sqrt(u) * 0.03;
        sum += textureSampleLevel(shadow_map, shadow_smooth, uv + off, 0.0).r;
    }
    return vec4f(sum / 16.0, 0.0, 0.0, 1.0);
}

@fragment
fn floor_fs(in: OnFloor) -> @location(0) vec4f {
    if g.eye.z < g.shadow_square.w {
        discard;
    }
    let local = (in.p.xy - g.shadow_square.xy) / g.shadow_square.z;
    let uv = vec2f(local.x * 0.5 + 0.5, 0.5 - local.y * 0.5);
    let dark = textureSampleLevel(shadow_map, shadow_smooth, uv, 0.0).r;
    // fading out toward the floor's sides, so it has no edge
    let fade = 1.0 - smoothstep(0.7, 1.0, max(abs(local.x), abs(local.y)));
    return vec4f(0.0, 0.0, 0.0, dark * 0.5 * fade);
}

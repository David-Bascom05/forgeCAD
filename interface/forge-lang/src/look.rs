//! Looks (`look`): an appearance for faces of the part, with an image texture laid on them if it
//! has one. Appearance only: nothing here enters the kernel's history, so the build, its stages
//! and fingerprints, the measures and every export are what they are without it. The faces are
//! kept by their kernel names and found again in the finished part (`resolve`), as a decal's are,
//! so a look follows its faces through every edit that keeps them
//! (research/gaps/robotics-rendering-plan.md §3, §4).
//!
//! ```text
//! red   = look(on: base.end, colour: "#B02020", rough: 0.35)
//! brass = look("Brass, polished", on: faces(of: boss))
//! oak   = look(on: base.end, texture: "oak.jpg", map: "planar", scale: 60, rotate: 15deg)
//! ```
//!
//! A look takes an appearance by name (the app's library: `appearances.toml`), and changes it by
//! any of `colour:`, `metal:`, `rough:`, `coat:`. A `texture:` image is multiplied into the base
//! colour, laid on the faces by its map, repeating every `scale` mm:
//! - `"planar"`: projected along the first face's normal (or `along:`)
//! - `"cylinder"`: wrapped round the faces' cylinder axis, the arc length true
//! - `"box"`: triplanar, projected along the part's axes, blended by the normal
//! - `"uv"`: each face by its own surface: a plane's frame, a cylinder's (and a cone's) angle and
//!   height, a sphere's latitude and longitude, anything else boxed
//!
//! Later looks are over earlier ones on a face they share, and decals are over looks. The image is
//! found and fenced as a decal's is, its bytes hashed into the run's inputs, and only its header is
//! read here: the renderer decodes it.

use crate::builtins::{ANG, Args, LEN, not_in_sketch, num_of, positive};
use crate::decal::{DecalNote, IMAGE_KINDS, Issue, face_named, faces_in, image_size};
use crate::error::{Error, Op, Warning};
use crate::eval::{Eval, R, Value};
use crate::feat_error::{FeatError, FileProblem};
use crate::syntax::{Arg, Span};
use crate::values::{Dim, Ty};
use forge_geom::Surface;
use forge_math::{Frame, UnitVec3, Vec3};
use forge_topo::{Body, Name};
use std::path::PathBuf;

const KEYS: &[&str] = &[
    "appearance",
    "on",
    "colour",
    "metal",
    "rough",
    "coat",
    "texture",
    "map",
    "scale",
    "rotate",
    "along",
];
/// The words `map:` takes for a texture.
pub const TEX_MAPS: &[&str] = &["planar", "cylinder", "box", "uv"];
/// A texture's repeat when `scale:` is not given, mm.
pub const DEFAULT_SCALE: f64 = 50.0;

/// How a texture is laid on a set of faces: a planar or cylindrical projection in `frame`, or
/// triplanar in the part's own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TexMap {
    /// Along the frame's -z, its x and y the image's right and up.
    Planar,
    /// Round the frame's z, from its x: (angle × radius, height).
    Cylinder { radius: f64 },
    /// Latitude and longitude about the frame's z, through its origin (× radius).
    Sphere { radius: f64 },
    /// Triplanar: the part's x, y, z planes blended by the normal.
    Box,
}

/// One placement of a texture: the faces (the mesh's numbers) it lays the image on, how.
#[derive(Clone, Debug, PartialEq)]
pub struct TexPlace {
    pub faces: Vec<u32>,
    pub map: TexMap,
    pub frame: Frame,
}

/// A look's image.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    /// The file as the document names it, where it was found (None: a `check`), its bytes' hash
    /// and its pixel size.
    pub file: String,
    pub path: Option<PathBuf>,
    pub hash: u128,
    pub px: (u32, u32),
    /// The word given (`map:`) and where each face set gets it.
    pub map: &'static str,
    pub along: Option<UnitVec3>,
    /// The image's side on the part, mm: it repeats every `scale`.
    pub scale: f64,
    /// Turned about the projection, radians.
    pub rotate: f64,
    pub places: Vec<TexPlace>,
}

/// A look as the run ends: what the renderer draws.
#[derive(Clone, Debug, PartialEq)]
pub struct LookOut {
    pub id: String,
    pub span: Span,
    /// Its faces by kernel name, and where they are in the finished part (the mesh's numbers).
    pub names: Vec<Name>,
    pub faces: Vec<u32>,
    /// The library's appearance, by name (None: the part's own, then changed).
    pub appearance: Option<String>,
    /// sRGB 0..1.
    pub colour: Option<[f64; 3]>,
    pub metal: Option<bool>,
    pub rough: Option<f64>,
    pub coat: Option<bool>,
    pub texture: Option<Texture>,
    pub reads: Vec<crate::error::ParamKey>,
}

impl LookOut {
    pub fn json(&self) -> forge_agent::json::Json {
        use forge_agent::json::Json;
        let opt_n = |v: Option<f64>| v.map_or(Json::Null, Json::from);
        let opt_b = |v: Option<bool>| v.map_or(Json::Null, Json::from);
        Json::obj(vec![
            ("id", self.id.as_str().into()),
            (
                "faces",
                Json::Arr(self.faces.iter().map(|&k| (k as f64).into()).collect()),
            ),
            (
                "appearance",
                self.appearance.as_deref().map_or(Json::Null, Json::from),
            ),
            (
                "colour",
                self.colour.map_or(Json::Null, |c| {
                    let b = c.map(|v| (v * 255.0).round() as u8);
                    format!("#{:02X}{:02X}{:02X}", b[0], b[1], b[2]).into()
                }),
            ),
            ("metal", opt_b(self.metal)),
            ("rough", opt_n(self.rough)),
            ("coat", opt_b(self.coat)),
            (
                "texture",
                self.texture.as_ref().map_or(Json::Null, |t| {
                    Json::obj(vec![
                        ("image", t.file.as_str().into()),
                        (
                            "pixels",
                            Json::Arr(vec![(t.px.0 as f64).into(), (t.px.1 as f64).into()]),
                        ),
                        ("map", t.map.into()),
                        ("scale", t.scale.into()),
                        ("rotate_deg", t.rotate.to_degrees().into()),
                    ])
                }),
            ),
        ])
    }

    /// Where on the image (repeating) a point of the part falls, through one placement: what the
    /// shader computes for planar, cylinder and sphere maps, in f64. Box maps blend three of
    /// these (`box_uvs`).
    pub fn uv(t: &Texture, place: &TexPlace, p: forge_math::Point3) -> [f64; 2] {
        let f = &place.frame;
        let q = p - f.origin;
        let (x, y, z) = (q.dot(f.x().get()), q.dot(f.y().get()), q.dot(f.z().get()));
        let (s, tt) = match place.map {
            TexMap::Planar | TexMap::Box => (x, y),
            TexMap::Cylinder { radius } => (forge_math::dmath::atan2(y, x) * radius, z),
            TexMap::Sphere { radius } => {
                let lon = forge_math::dmath::atan2(y, x);
                let lat = forge_math::dmath::atan2(z, (x * x + y * y).sqrt());
                (lon * radius, lat * radius)
            }
        };
        let (c, sn) = (forge_math::dmath::cos(t.rotate), forge_math::dmath::sin(t.rotate));
        let (s, tt) = (c * s + sn * tt, -sn * s + c * tt);
        [s / t.scale, -tt / t.scale]
    }
}

/// What a look's statement gave: its numbers before the faces are found again.
#[derive(Clone, Debug)]
pub struct LookSpec {
    pub out: LookOut,
    /// The faces' first plane, for a planar texture with no `along:`.
    pub plane: Option<Frame>,
}

/// `#RRGGBB` as sRGB 0..1.
fn hex(s: &str) -> Option<[f64; 3]> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let c = |k: usize| {
        u8::from_str_radix(&h[k..k + 2], 16)
            .ok()
            .map(|v| v as f64 / 255.0)
    };
    Some([c(0)?, c(2)?, c(4)?])
}

fn text_of(a: &Args, k: &'static str, what: &'static str) -> R<Option<String>> {
    match a.opt(k) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.to_string())),
        Some(o) => Err(Error::WrongType {
            span: a.span(k),
            what,
            want: Ty::Str,
            found: o.ty(),
        }),
    }
}

/// `look([APPEARANCE], on: FACES, colour:, metal:, rough:, coat:, texture:, map:, scale:, rotate:,
/// along:)`.
pub fn look(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    not_in_sketch(ev, "look", span)?;
    let id = ev.take_id("look", span)?;
    let a = Args::bind(ev, "look", KEYS, args, span)?;
    let appearance = text_of(
        &a,
        "appearance",
        "the look's appearance (its name in the library)",
    )?;
    if appearance.as_deref().is_some_and(|s| s.trim().is_empty()) {
        return Err(Error::BadValue {
            span: a.span("appearance"),
            what: "the look's appearance (a name in the library)",
            value: 0.0,
        });
    }
    let colour = match text_of(&a, "colour", "the look's colour (\"#RRGGBB\")")? {
        None => None,
        Some(s) => Some(hex(&s).ok_or(Error::BadValue {
            span: a.span("colour"),
            what: "the look's colour (\"#RRGGBB\", hex)",
            value: 0.0,
        })?),
    };
    let metal = a.opt("metal").is_some().then(|| a.flag("metal")).transpose()?;
    let coat = a.opt("coat").is_some().then(|| a.flag("coat")).transpose()?;
    let rough = match a.opt("rough") {
        None => None,
        Some(v) => {
            let r = num_of(
                v,
                &[Dim::Ratio, Dim::Count],
                a.span("rough"),
                "the look's roughness",
            )?
            .v;
            if !(0.0..=1.0).contains(&r) {
                return Err(Error::BadValue {
                    span: a.span("rough"),
                    what: "the look's roughness (0 to 1)",
                    value: r,
                });
            }
            Some(r)
        }
    };
    let file = text_of(&a, "texture", "the look's texture (an image file)")?;
    if appearance.is_none()
        && colour.is_none()
        && metal.is_none()
        && rough.is_none()
        && coat.is_none()
        && file.is_none()
    {
        return Err(Error::MissingArg {
            span,
            func: "look",
            arg: "an appearance, a colour, metal, rough, coat or a texture",
        });
    }
    let mut names = vec![];
    let mut plane = None;
    faces_in(&a.req("on")?, a.span("on"), &mut names, &mut plane)?;
    let map = crate::wired::word(&a, "map", TEX_MAPS)?;
    let scale = match a.num("scale", LEN)? {
        Some(s) => positive(&s, a.span("scale"), "a texture's scale")?,
        None => DEFAULT_SCALE,
    };
    let rotate = a.num("rotate", ANG)?.map_or(0.0, |r| r.v);
    let along = match a.opt("along") {
        Some(v) => crate::builtins::dir_of(v, a.span("along"))?.normalize(),
        None => None,
    };
    if file.is_none() {
        for k in ["map", "scale", "rotate", "along"] {
            if a.opt(k).is_some() {
                return Err(FeatError::Conflict {
                    span: a.span(k),
                    func: "look",
                    a: "a texture's placement",
                    b: "no texture",
                }
                .into());
            }
        }
    }
    let texture = match file {
        None => None,
        Some(file) => {
            let (mut path, mut hash, mut px) = (None, 0u128, (0u32, 0u32));
            if ev.dir.is_some() || ev.b.building {
                let p = crate::media::find(
                    ev.dir.as_deref(),
                    ev.root.as_deref(),
                    &file,
                    IMAGE_KINDS,
                    a.span("texture"),
                )?;
                let err = |problem| -> Error {
                    FeatError::File {
                        span: a.span("texture"),
                        file: file.clone(),
                        problem,
                    }
                    .into()
                };
                let bytes = crate::deps::read_plain(&p, crate::media::MAX_ASSET_BYTES)
                    .map_err(|_| err(FileProblem::Unreadable("could not be read".into())))?;
                crate::deps::read(&p, Some(&bytes));
                px = image_size(&bytes)
                    .ok_or_else(|| err(FileProblem::Unreadable("no PNG or JPEG image".into())))?;
                hash = forge_math::hash::hash128(&bytes);
                path = Some(p);
            }
            Some(Texture {
                file,
                path,
                hash,
                px,
                map: map.unwrap_or("uv"),
                along,
                scale,
                rotate,
                places: vec![],
            })
        }
    };
    let reads = std::mem::take(&mut ev.reads)
        .iter()
        .map(|k| (**k).clone())
        .collect();
    ev.looks.push(LookSpec {
        out: LookOut {
            id: id.clone(),
            span,
            names,
            faces: vec![],
            appearance,
            colour,
            metal,
            rough,
            coat,
            texture,
            reads,
        },
        plane,
    });
    Ok(Value::Str(id.into()))
}

/// A face's frame and texture map as `uv` lays it: by its own surface.
fn face_place(body: &Body, f: forge_topo::FaceId) -> (TexMap, Frame) {
    let face = body.face(f);
    match &face.surface {
        Surface::Plane(p) => (
            TexMap::Planar,
            if face.same_sense {
                p.frame
            } else {
                p.frame.flipped()
            },
        ),
        Surface::Cylinder(c) => (TexMap::Cylinder { radius: c.radius }, c.frame),
        Surface::Sphere(s) => (TexMap::Sphere { radius: s.radius }, s.frame),
        _ => (TexMap::Box, Frame::WORLD),
    }
}

/// The looks as the finished part has them: each one's faces found again by name, its texture
/// placed on them, and its warnings.
pub fn resolve(specs: &[LookSpec], body: Option<&Body>) -> (Vec<LookOut>, Vec<Warning>) {
    let mut outs = vec![];
    let mut notes = vec![];
    for s in specs {
        let mut l = s.out.clone();
        let warn = |l: &LookOut, issue, fixes| {
            Warning::Decal(Box::new(DecalNote {
                span: l.span,
                id: l.id.clone(),
                issue,
                fixes,
            }))
        };
        let Some(b) = body else {
            outs.push(l);
            continue;
        };
        let ids: Vec<forge_topo::FaceId> = b.face_ids().collect();
        l.faces = ids
            .iter()
            .enumerate()
            .filter(|(_, f)| l.names.contains(&b.face(**f).name))
            .map(|(k, _)| k as u32)
            .collect();
        if l.faces.is_empty() {
            notes.push(warn(&l, Issue::LookFacesGone, vec![]));
            outs.push(l);
            continue;
        }
        let first = l.names.first().and_then(|n| face_named(b, *n));
        let (lid, lspan) = (l.id.clone(), l.span);
        let faces = l.faces.clone();
        if let Some(t) = &mut l.texture {
            t.places = match t.map {
                "planar" => {
                    let base = s
                        .plane
                        .or_else(|| first.map(|f| face_place(b, f).1))
                        .unwrap_or(Frame::WORLD);
                    let frame = match t.along {
                        Some(d) => {
                            let z = -d.get();
                            let z = z.normalize().unwrap_or(UnitVec3::Z);
                            let hint = if base.x().get().cross(z.get()).length() > 1e-9 {
                                base.x().get()
                            } else {
                                Vec3::X
                            };
                            Frame::from_zx(base.origin, z, hint).unwrap_or(Frame::from_z(base.origin, z))
                        }
                        None => base,
                    };
                    vec![TexPlace {
                        faces: faces.clone(),
                        map: TexMap::Planar,
                        frame,
                    }]
                }
                "cylinder" => match first.map(|f| (f, &b.face(f).surface)) {
                    Some((_, Surface::Cylinder(c))) => vec![TexPlace {
                        faces: faces.clone(),
                        map: TexMap::Cylinder { radius: c.radius },
                        frame: c.frame,
                    }],
                    _ => {
                        notes.push(Warning::Decal(Box::new(DecalNote {
                            span: lspan,
                            id: lid.clone(),
                            issue: Issue::LookMap,
                            fixes: vec![Op::SetArg {
                                id: lid.clone(),
                                arg: "map".into(),
                                text: "\"box\"".into(),
                            }],
                        })));
                        vec![TexPlace {
                            faces: faces.clone(),
                            map: TexMap::Box,
                            frame: Frame::WORLD,
                        }]
                    }
                },
                "box" => vec![TexPlace {
                    faces: faces.clone(),
                    map: TexMap::Box,
                    frame: Frame::WORLD,
                }],
                // uv: each face by its surface, faces of one surface together
                _ => {
                    let mut places: Vec<TexPlace> = vec![];
                    for &k in &faces {
                        let (map, frame) = face_place(b, ids[k as usize]);
                        match places.iter_mut().find(|p| p.map == map && p.frame == frame) {
                            Some(p) => p.faces.push(k),
                            None => places.push(TexPlace {
                                faces: vec![k],
                                map,
                                frame,
                            }),
                        }
                    }
                    places
                }
            };
        }
        outs.push(l);
    }
    (outs, notes)
}

/// The text of the keyword argument `key` of the call at `call` (its source), as written: None
/// when the call has none.
fn arg_text<'a>(call: &'a str, key: &str) -> Option<&'a str> {
    let b = call.as_bytes();
    let (mut depth, mut i, mut q) = (0i32, 0usize, false);
    while i < b.len() {
        let c = b[i];
        if q {
            q = c != b'"';
            i += 1;
            continue;
        }
        match c {
            b'"' => q = true,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ if depth == 1
                && call[i..].starts_with(key)
                && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) =>
            {
                let rest = call[i + key.len()..].trim_start();
                if let Some(v) = rest.strip_prefix(':') {
                    let start = call.len() - v.len();
                    let (mut d, mut q2) = (0i32, false);
                    for (k, ch) in call[start..].char_indices() {
                        if q2 {
                            q2 = ch != '"';
                            continue;
                        }
                        match ch {
                            '"' => q2 = true,
                            '(' | '[' | '{' => d += 1,
                            ')' | ']' | '}' if d == 0 => return Some(call[start..start + k].trim()),
                            ')' | ']' | '}' => d -= 1,
                            ',' if d == 0 => return Some(call[start..start + k].trim()),
                            _ => {}
                        }
                    }
                    return Some(call[start..].trim());
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The `on:` text of `look` with the face `anchor` added (` + anchor`), every face it had kept
/// as written; Err when it already has it or its `on:` cannot be read. `src` is the document.
pub fn on_with(src: &str, look: &LookOut, anchor: &str) -> Result<String, String> {
    let call = src
        .get(look.span.lo as usize..look.span.hi as usize)
        .ok_or("the look's text is not in the document")?;
    let on = arg_text(call, "on").ok_or("the look has no on:")?;
    if on.split('+').any(|p| p.trim() == anchor) {
        return Err(format!("{} already has {anchor}", look.id));
    }
    Ok(format!("{on} + {anchor}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::Point3;

    #[test]
    fn a_face_is_added_to_on_as_written() {
        let src = "red = look(\"Brass\", on: base.end + boss.side, colour: \"#FF0000\")";
        let l = LookOut {
            id: "red".into(),
            span: Span::new(6, src.len()),
            names: vec![],
            faces: vec![],
            appearance: None,
            colour: None,
            metal: None,
            rough: None,
            coat: None,
            texture: None,
            reads: vec![],
        };
        assert_eq!(
            on_with(src, &l, "boss.end").unwrap(),
            "base.end + boss.side + boss.end"
        );
        assert!(on_with(src, &l, "base.end").is_err());
        let src = "red = look(on: faces(of: boss, shape: \"cyl\"), rough: 0.2)";
        let l = LookOut {
            span: Span::new(6, src.len()),
            ..l
        };
        assert_eq!(
            on_with(src, &l, "base.end").unwrap(),
            "faces(of: boss, shape: \"cyl\") + base.end"
        );
    }

    #[test]
    fn colours_read_as_hex() {
        assert_eq!(hex("#FF0080"), Some([1.0, 0.0, 128.0 / 255.0]));
        assert_eq!(hex("abc"), None);
    }

    #[test]
    fn a_planar_texture_repeats_every_scale() {
        let t = Texture {
            file: "x.png".into(),
            path: None,
            hash: 0,
            px: (8, 8),
            map: "planar",
            along: None,
            scale: 20.0,
            rotate: 0.0,
            places: vec![],
        };
        let place = TexPlace {
            faces: vec![0],
            map: TexMap::Planar,
            frame: Frame::WORLD,
        };
        assert_eq!(LookOut::uv(&t, &place, Point3::new(10.0, 0.0, 0.0)), [0.5, -0.0]);
        assert_eq!(LookOut::uv(&t, &place, Point3::new(0.0, 40.0, 3.0)), [0.0, -2.0]);
        let cyl = TexPlace {
            faces: vec![0],
            map: TexMap::Cylinder { radius: 10.0 },
            frame: Frame::WORLD,
        };
        // a quarter turn round r 10 is 15.708 mm of arc
        let uv = LookOut::uv(&t, &cyl, Point3::new(0.0, 10.0, 5.0));
        assert!((uv[0] - std::f64::consts::FRAC_PI_2 * 10.0 / 20.0).abs() < 1e-12);
        assert!((uv[1] + 0.25).abs() < 1e-12);
    }
}

//! Decals (`decal`): an image placed on faces of the part. Appearance only: nothing here enters
//! the kernel's history, so the build, its stages and fingerprints, the measures and every
//! export are what they are without it. The faces are kept by their kernel names and found again
//! in the finished part (`resolve`), so a decal follows its faces through every edit that keeps
//! them; its placement is worked out from the faces' own surfaces each run. The image is found and
//! fenced as a font is, its bytes hashed into the run's inputs (an edit to it reruns the part) and
//! only its header read here: the renderer decodes it (research/render/decal.md).

use crate::builtins::{ANG, Args, LEN, not_in_sketch, num_of, point_of, positive};
use crate::error::{Error, Op, Warning};
use crate::eval::{Eval, R, Value};
use crate::feat_error::{FeatError, FileProblem};
use crate::syntax::{Arg, Span};
use crate::values::{Dim, Ty};
use forge_geom::Surface;
use forge_math::{Frame, Point3, Vec3};
use forge_topo::{Body, Name};
use std::path::PathBuf;

/// The image files a decal reads.
pub const IMAGE_KINDS: &[&str] = &["png", "jpg", "jpeg"];
/// The words `map:` takes.
pub const MAPS: &[&str] = &["planar", "cylinder"];
/// An image's size when no `width:` or `height:` is given: this many mm a pixel.
pub const MM_PER_PX: f64 = 0.1;
const KEYS: &[&str] = &[
    "image", "on", "map", "along", "at", "width", "height", "rotate", "mirror", "opacity",
];

/// How the image is laid on the faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Map {
    /// Projected along `-z` of the frame onto the faces.
    Planar,
    /// Wrapped round the frame's z (the cylinder's axis), the arc length true.
    Cylinder { radius: f64 },
}

/// A decal as the run ends: what the renderer draws, plain numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct DecalOut {
    pub id: String,
    /// The statement making it, and its call.
    pub span: Span,
    /// The file as the document names it, and where it was found (None: not found; a `check`).
    pub file: String,
    pub path: Option<PathBuf>,
    /// The hash of the file's bytes (0: not read).
    pub hash: u128,
    /// The image's size in pixels (0, 0: not read).
    pub px: (u32, u32),
    /// Its faces by kernel name, and where they are in the finished part (`Body::face_ids`'s
    /// order, the mesh's): empty when none is left.
    pub names: Vec<Name>,
    pub faces: Vec<u32>,
    pub map: Map,
    /// Planar: the image's centre, x right and y up across it, z towards the eye. Cylinder: the
    /// axis frame, z along the axis, angle 0 along x.
    pub frame: Frame,
    /// Cylinder: the centre's angle (rad) and height along the axis; planar (0, 0).
    pub at: [f64; 2],
    /// Width and height in mm.
    pub size: [f64; 2],
    /// Turned about the eye's direction, in radians, counter-clockwise as seen.
    pub rotate: f64,
    pub mirror: bool,
    pub opacity: f64,
    /// Planar: the face's plane its `at: (x, y)` is in (a sketch on the face has it).
    pub plane: Option<Frame>,
    /// The params its arguments read: what it uses, as a feature's dimensions say.
    pub reads: Vec<crate::error::ParamKey>,
}

impl DecalOut {
    /// Where on the image a point on the part falls: (u, v) with (0, 0) the image's top left and
    /// (1, 1) its bottom right; outside [0, 1] it is off the image. What `decal_fs` and the tracer
    /// compute, in f64.
    pub fn uv(&self, p: Point3) -> [f64; 2] {
        let f = &self.frame;
        let q = p - f.origin;
        let (s, t) = match self.map {
            Map::Planar => (q.dot(f.x().get()), q.dot(f.y().get())),
            Map::Cylinder { radius } => {
                let (x, y, z) = (q.dot(f.x().get()), q.dot(f.y().get()), q.dot(f.z().get()));
                (
                    wrap_angle(forge_math::dmath::atan2(y, x) - self.at[0]) * radius,
                    z - self.at[1],
                )
            }
        };
        let (c, sn) = (
            forge_math::dmath::cos(self.rotate),
            forge_math::dmath::sin(self.rotate),
        );
        let (s, t) = (c * s + sn * t, -sn * s + c * t);
        let u = s / self.size[0] + 0.5;
        let v = 0.5 - t / self.size[1];
        [if self.mirror { 1.0 - u } else { u }, v]
    }

    /// What `fg build --json` says of it: appearance only, so no geometry.
    pub fn json(&self) -> forge_agent::json::Json {
        use forge_agent::json::Json;
        let n = |v: f64| Json::from(forge_agent::short(v).parse::<f64>().unwrap_or(v));
        let c = self.centre();
        Json::obj(vec![
            ("id", self.id.as_str().into()),
            ("image", self.file.as_str().into()),
            (
                "pixels",
                Json::Arr(vec![(self.px.0 as f64).into(), (self.px.1 as f64).into()]),
            ),
            (
                "map",
                match self.map {
                    Map::Planar => "planar",
                    Map::Cylinder { .. } => "cylinder",
                }
                .into(),
            ),
            (
                "faces",
                Json::Arr(self.faces.iter().map(|&k| (k as f64).into()).collect()),
            ),
            ("centre", Json::Arr(vec![n(c.x), n(c.y), n(c.z)])),
            ("size", Json::Arr(vec![n(self.size[0]), n(self.size[1])])),
            ("rotate_deg", n(self.rotate.to_degrees())),
            ("mirror", self.mirror.into()),
            ("opacity", n(self.opacity)),
        ])
    }

    /// The image's centre on the part.
    pub fn centre(&self) -> Point3 {
        let f = &self.frame;
        match self.map {
            Map::Planar => f.origin,
            Map::Cylinder { radius } => {
                let (a, h) = (self.at[0], self.at[1]);
                f.origin
                    + f.x().get() * (radius * forge_math::dmath::cos(a))
                    + f.y().get() * (radius * forge_math::dmath::sin(a))
                    + f.z().get() * h
            }
        }
    }
}

/// An angle in (-pi, pi].
fn wrap_angle(a: f64) -> f64 {
    let t = std::f64::consts::TAU;
    let r = a - t * (a / t).round();
    if r <= -std::f64::consts::PI { r + t } else { r }
}

/// What a decal's statement gave: its numbers before the faces are found again.
#[derive(Clone, Debug)]
pub struct DecalSpec {
    pub out: DecalOut,
    /// The span of `on:`, `at:` and `map:`, for the warnings.
    pub on_span: Span,
    pub map_span: Span,
    pub map_given: bool,
}

/// What a decal can be warned of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    /// None of its faces is in the finished part.
    FacesGone,
    /// Its centre lies on none of its faces.
    OffFace,
    /// `map: "cylinder"` on faces that are not one cylinder.
    Map,
    /// A look's faces are none of them in the finished part (`look.rs`).
    LookFacesGone,
    /// A look's `map: "cylinder"` on faces that are not one cylinder.
    LookMap,
}

impl Issue {
    pub fn kind(self) -> &'static str {
        match self {
            Issue::FacesGone => "DecalFacesGone",
            Issue::OffFace => "DecalOffFace",
            Issue::Map => "DecalMap",
            Issue::LookFacesGone => "LookFacesGone",
            Issue::LookMap => "LookMap",
        }
    }
    pub fn words(self) -> &'static str {
        match self {
            Issue::FacesGone => "none of the decal's faces is left in the finished part: it is not drawn",
            Issue::OffFace => "the decal's centre lies on none of its faces",
            Issue::Map => "a cylinder map needs faces of one cylinder",
            Issue::LookFacesGone => "none of the look's faces is left in the finished part: it is not drawn",
            Issue::LookMap => "a cylinder map needs faces of one cylinder: the texture is boxed instead",
        }
    }
}

/// A decal's warning: its statement, its id, what, and the fixes.
#[derive(Clone, Debug, PartialEq)]
pub struct DecalNote {
    pub span: Span,
    pub id: String,
    pub issue: Issue,
    pub fixes: Vec<Op>,
}

/// The faces a value names: an anchor's, a selection's, a list of them.
pub(crate) fn faces_in(v: &Value, span: Span, out: &mut Vec<Name>, plane: &mut Option<Frame>) -> R<()> {
    match v {
        Value::Faces(f) => {
            out.extend(f.names.iter().copied());
            if plane.is_none() {
                *plane = f.plane;
            }
            Ok(())
        }
        Value::List(xs) | Value::Tuple(xs) => xs.iter().try_for_each(|x| faces_in(x, span, out, plane)),
        Value::Unresolved => Ok(()),
        o => Err(Error::WrongType {
            span,
            what: "the decal's faces",
            want: Ty::Faces,
            found: o.ty(),
        }),
    }
}

/// The pixel size a PNG or JPEG's header gives, if it is one.
pub fn image_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        // IHDR first: length, tag, width, height (big-endian)
        if b.get(12..16) != Some(b"IHDR") {
            return None;
        }
        let w = u32::from_be_bytes(b.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(b.get(20..24)?.try_into().ok()?);
        return (w > 0 && h > 0).then_some((w, h));
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        // the segments in turn to the first start of frame (SOF0..SOF15 but DHT, JPG, DAC)
        let mut k = 2;
        while k + 4 <= b.len() {
            if b[k] != 0xFF {
                return None;
            }
            let m = b[k + 1];
            if m == 0xFF {
                k += 1;
                continue;
            }
            if m == 0xD8 || (0xD0..=0xD7).contains(&m) || m == 0x01 {
                k += 2;
                continue;
            }
            let len = u16::from_be_bytes([b[k + 2], b[k + 3]]) as usize;
            if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                let h = u16::from_be_bytes([*b.get(k + 5)?, *b.get(k + 6)?]) as u32;
                let w = u16::from_be_bytes([*b.get(k + 7)?, *b.get(k + 8)?]) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            if len < 2 {
                return None;
            }
            k += 2 + len;
        }
    }
    None
}

/// The face of `body` a name is, first of them.
pub(crate) fn face_named(body: &Body, n: Name) -> Option<forge_topo::FaceId> {
    body.face_ids().find(|&f| body.face(f).name == n)
}

/// The middle of the faces' box.
fn faces_middle(body: &Body, names: &[Name]) -> Option<Point3> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for f in body.face_ids().filter(|&f| names.contains(&body.face(f).name)) {
        let b = body.face_box(f);
        for (k, iv) in [b.x, b.y, b.z].iter().enumerate() {
            lo[k] = lo[k].min(iv.lo);
            hi[k] = hi[k].max(iv.hi);
        }
    }
    lo[0].is_finite().then(|| {
        Point3::new(
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
        )
    })
}

/// `decal(IMAGE, on: FACES, ..)`.
pub fn decal(ev: &mut Eval, args: &[Arg], span: Span) -> R<Value> {
    not_in_sketch(ev, "decal", span)?;
    let id = ev.take_id("decal", span)?;
    let a = Args::bind(ev, "decal", KEYS, args, span)?;
    let file = match a.req("image")? {
        Value::Str(s) => s.to_string(),
        o => {
            return Err(Error::WrongType {
                span: a.span("image"),
                what: "the decal's image",
                want: Ty::Str,
                found: o.ty(),
            });
        }
    };
    // the file: found beside the part, fenced, its bytes an input of the run
    let (mut path, mut hash, mut px) = (None, 0u128, (0u32, 0u32));
    if ev.dir.is_some() || ev.b.building {
        let p = crate::media::find(
            ev.dir.as_deref(),
            ev.root.as_deref(),
            &file,
            IMAGE_KINDS,
            a.span("image"),
        )?;
        let err = |problem| -> Error {
            FeatError::File {
                span: a.span("image"),
                file: file.clone(),
                problem,
            }
            .into()
        };
        let bytes = crate::deps::read_plain(&p, crate::media::MAX_ASSET_BYTES)
            .map_err(|_| err(FileProblem::Unreadable("could not be read".into())))?;
        crate::deps::read(&p, Some(&bytes));
        px = image_size(&bytes).ok_or_else(|| err(FileProblem::Unreadable("no PNG or JPEG image".into())))?;
        hash = forge_math::hash::hash128(&bytes);
        path = Some(p);
    }
    let mut names = vec![];
    let mut plane = None;
    faces_in(&a.req("on")?, a.span("on"), &mut names, &mut plane)?;
    let map_word = crate::wired::word(&a, "map", MAPS)?;
    // sizes: one of width and height, the image's aspect the other
    let width = a.num("width", LEN)?;
    let height = a.num("height", LEN)?;
    if let Some(w) = &width {
        positive(w, a.span("width"), "a decal's width")?;
    }
    if let Some(h) = &height {
        positive(h, a.span("height"), "a decal's height")?;
    }
    if width.is_some() && height.is_some() {
        return Err(Error::BadValue {
            span: a.span("height"),
            what: "a decal's height with its width (give one: the image keeps its aspect)",
            value: height.as_ref().map_or(0.0, |h| h.v),
        });
    }
    let aspect = if px.0 > 0 { px.1 as f64 / px.0 as f64 } else { 1.0 };
    let size = match (&width, &height) {
        (Some(w), _) => [w.v, w.v * aspect],
        (_, Some(h)) => [h.v / aspect, h.v],
        _ if px.0 > 0 => [px.0 as f64 * MM_PER_PX, px.1 as f64 * MM_PER_PX],
        _ => [10.0, 10.0],
    };
    let rotate = a.num("rotate", ANG)?.map_or(0.0, |r| r.v);
    let mirror = a.flag("mirror")?;
    let opacity = match a.opt("opacity") {
        None => 1.0,
        Some(v) => {
            let n = num_of(v, &[Dim::Ratio, Dim::Count], a.span("opacity"), "opacity")?;
            if !(0.0..=1.0).contains(&n.v) {
                return Err(Error::BadValue {
                    span: a.span("opacity"),
                    what: "a decal's opacity (0 to 1)",
                    value: n.v,
                });
            }
            n.v
        }
    };
    let along = match a.opt("along") {
        Some(v) => Some(crate::builtins::dir_of(v, a.span("along"))?),
        None => None,
    };
    let at = a.opt("at");
    // the faces' surfaces, as built so far; in a check, nothing to lay it on
    let body = ev.b.building.then(|| ev.b.body().cloned()).flatten();
    let first = body
        .as_ref()
        .and_then(|b| Some((b, face_named(b, *names.first()?)?)));
    let cyl = first.and_then(|(b, f)| match &b.face(f).surface {
        Surface::Cylinder(c) => Some(*c),
        _ => None,
    });
    let cylinder = match map_word {
        Some("cylinder") => true,
        Some(_) => false,
        None => cyl.is_some(),
    };
    let mut out = DecalOut {
        id: id.clone(),
        span,
        file,
        path,
        hash,
        px,
        names: names.clone(),
        faces: vec![],
        map: Map::Planar,
        frame: Frame::WORLD,
        at: [0.0, 0.0],
        size,
        rotate,
        mirror,
        opacity,
        plane: None,
        reads: vec![],
    };
    let middle = body.as_ref().and_then(|b| faces_middle(b, &names));
    match (cylinder, cyl) {
        (true, Some(c)) => {
            let f = c.frame;
            out.map = Map::Cylinder { radius: c.radius };
            out.frame = f;
            let angle_height = |p: Point3| {
                let l = f.point_to_local(p);
                [forge_math::dmath::atan2(l.y, l.x), l.z]
            };
            out.at = match at {
                Some(Value::Tuple(t)) if t.len() == 2 => {
                    let ang = num_of(t[0].clone(), ANG, a.span("at"), "the decal's angle")?;
                    let h = num_of(t[1].clone(), LEN, a.span("at"), "the decal's height")?;
                    [ang.v, h.v]
                }
                Some(v) => angle_height(point_of(ev, v, a.span("at"))?),
                None => middle.map_or([0.0, 0.0], angle_height),
            };
        }
        _ => {
            // a plane: the face's own (a sketch on it has the same), else its surface's; the
            // projection along `along` or that plane's normal
            let surf = first.and_then(|(b, f)| match &b.face(f).surface {
                Surface::Plane(p) => Some(if b.face(f).same_sense {
                    p.frame
                } else {
                    p.frame.flipped()
                }),
                _ => None,
            });
            let base = plane.or(surf);
            let z = along
                .and_then(|d| (-d).normalize())
                .or(base.map(|p| p.z()))
                .unwrap_or(forge_math::UnitVec3::Z);
            let x_hint = base.map_or(Vec3::X, |p| p.x().get());
            let x_hint = if x_hint.cross(z.get()).length() < 1e-9 {
                base.map_or(Vec3::Y, |p| p.y().get())
            } else {
                x_hint
            };
            let origin_frame = base.unwrap_or(Frame::WORLD);
            let centre = match at {
                Some(Value::Tuple(t)) if t.len() == 2 => {
                    let x = num_of(t[0].clone(), LEN, a.span("at"), "the decal's x")?;
                    let y = num_of(t[1].clone(), LEN, a.span("at"), "the decal's y")?;
                    origin_frame.plane_point(forge_math::Point2::new(x.v, y.v))
                }
                Some(v) => point_of(ev, v, a.span("at"))?,
                None => middle.unwrap_or(origin_frame.origin),
            };
            // onto the face's plane along the projection
            let centre = match base {
                Some(p) => {
                    let n = p.z().get();
                    let d = z.get().dot(n);
                    if d.abs() > 1e-9 {
                        centre - z.get() * ((centre - p.origin).dot(n) / d)
                    } else {
                        centre
                    }
                }
                None => centre,
            };
            out.frame = Frame::from_zx(centre, z, x_hint).unwrap_or(Frame::from_z(centre, z));
            out.plane = base;
        }
    }
    // what it read is its own, not the next feature's
    out.reads = std::mem::take(&mut ev.reads)
        .iter()
        .map(|k| (**k).clone())
        .collect();
    ev.decals.push(DecalSpec {
        out,
        on_span: a.span("on"),
        map_span: a.span("map"),
        map_given: map_word == Some("cylinder") && cyl.is_none() && body.is_some(),
    });
    Ok(Value::Str(id.into()))
}

/// The decals as the finished part has them: each one's faces found again by name, and its
/// warnings.
pub fn resolve(specs: &[DecalSpec], body: Option<&Body>) -> (Vec<DecalOut>, Vec<Warning>) {
    let mut outs = vec![];
    let mut notes = vec![];
    for s in specs {
        let mut d = s.out.clone();
        let warn = |issue, fixes| {
            Warning::Decal(Box::new(DecalNote {
                span: d.span,
                id: d.id.clone(),
                issue,
                fixes,
            }))
        };
        if s.map_given {
            notes.push(warn(
                Issue::Map,
                vec![Op::SetArg {
                    id: d.id.clone(),
                    arg: "map".into(),
                    text: "\"planar\"".into(),
                }],
            ));
        }
        let Some(b) = body else {
            outs.push(d);
            continue;
        };
        let ids: Vec<forge_topo::FaceId> = b.face_ids().collect();
        d.faces = ids
            .iter()
            .enumerate()
            .filter(|(_, f)| d.names.contains(&b.face(**f).name))
            .map(|(k, _)| k as u32)
            .collect();
        if d.faces.is_empty() {
            notes.push(warn(Issue::FacesGone, vec![]));
        } else {
            let index = forge_bool::Index::new(b);
            let c = d.centre();
            let on = d.faces.iter().any(|&k| {
                let f = ids[k as usize];
                // the centre onto the face's surface first: a planar decal projects along -z
                let p = match &b.face(f).surface {
                    Surface::Plane(pl) => {
                        let n = pl.frame.z().get();
                        let z = d.frame.z().get();
                        let dd = z.dot(n);
                        if dd.abs() < 1e-9 {
                            return false;
                        }
                        c - z * ((c - pl.frame.origin).dot(n) / dd)
                    }
                    _ => c,
                };
                index.point_in_face(f, p) != forge_bool::Where::Outside
            });
            if !on {
                notes.push(warn(Issue::OffFace, vec![]));
            }
        }
        outs.push(d);
    }
    (outs, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planar() -> DecalOut {
        DecalOut {
            id: "logo".into(),
            span: Span::default(),
            file: "logo.png".into(),
            path: None,
            hash: 0,
            px: (200, 100),
            names: vec![],
            faces: vec![],
            map: Map::Planar,
            frame: Frame::WORLD.with_origin(Point3::new(10.0, 5.0, 2.0)),
            at: [0.0, 0.0],
            size: [20.0, 10.0],
            rotate: 0.0,
            mirror: false,
            opacity: 1.0,
            plane: None,
            reads: vec![],
        }
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn planar_corners_and_centre() {
        let d = planar();
        assert!(close(d.uv(Point3::new(10.0, 5.0, 2.0)), [0.5, 0.5]));
        // top left: x -10, y +5
        assert!(close(d.uv(Point3::new(0.0, 10.0, 2.0)), [0.0, 0.0]));
        assert!(close(d.uv(Point3::new(20.0, 0.0, 9.0)), [1.0, 1.0]));
        let m = DecalOut {
            mirror: true,
            ..planar()
        };
        assert!(close(m.uv(Point3::new(0.0, 10.0, 2.0)), [1.0, 0.0]));
    }

    #[test]
    fn rotation_turns_the_image_counter_clockwise() {
        let d = DecalOut {
            rotate: std::f64::consts::FRAC_PI_2,
            ..planar()
        };
        // turned a quarter: the image's right edge middle now points up (+y)
        assert!(close(d.uv(Point3::new(10.0, 15.0, 2.0)), [1.0, 0.5]));
    }

    #[test]
    fn cylinder_arc_length_is_true() {
        let d = DecalOut {
            map: Map::Cylinder { radius: 10.0 },
            frame: Frame::WORLD,
            at: [0.0, 5.0],
            size: [std::f64::consts::PI * 10.0, 10.0],
            ..planar()
        };
        assert!(close(d.uv(Point3::new(10.0, 0.0, 5.0)), [0.5, 0.5]));
        // a quarter turn round is half the width (pi r / 2 of pi r)
        assert!(close(d.uv(Point3::new(0.0, 10.0, 10.0)), [1.0, 0.0]));
        assert!(close(d.uv(Point3::new(0.0, -10.0, 0.0)), [0.0, 1.0]));
        let c = d.centre();
        assert!((c - Point3::new(10.0, 0.0, 5.0)).length() < 1e-12);
    }

    #[test]
    fn headers_give_sizes() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(300u32.to_be_bytes());
        png.extend(120u32.to_be_bytes());
        assert_eq!(image_size(&png), Some((300, 120)));
        let jpg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 11, 8, 0, 50, 0, 80, 3, 0, 0, 0,
        ];
        assert_eq!(image_size(&jpg), Some((80, 50)));
        assert_eq!(image_size(b"GIF89a"), None);
    }
}

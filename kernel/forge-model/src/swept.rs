//! Sweep, coil and loft features: their settings and ends, the tools they build, and the tools'
//! analytic solids (a sweep's stretches are prisms and solids of revolution; a coil is tested
//! turn by turn; a loft only by its box).

use crate::{Combine, ExtentError, Feature, History, RegenError, Target, Tool, cut_root, seg2, tool};
use forge_bool::{Op, Seg2, Shape};
use forge_geom::CurveGeom;
use forge_geom::screw::Section;
use forge_math::{Box3, Point2, Point3, UnitVec3, Vec3, dmath, tol};
use forge_ops::{
    Axis2, Handed, LoftGuides, LoftKind, PathSeg, Profile, Stretch, Winding, coil, coil_motion,
    loft_and_bounds, loft_bounds, sweep, sweep_stretches, sweep_unchecked,
};
use forge_topo::Body;

/// Sweep a profile along a tangent-continuous path of lines and arcs, square to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    pub profile: Profile,
    pub path: Vec<PathSeg>,
    pub ends: PathEnds,
    pub op: Combine,
    /// Where the path turns a corner, how the walls meet there.
    pub corners: Corners,
}

/// How a sweep's walls meet where its path turns a corner (pieces that meet but not tangent).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corners {
    /// Each run cut at the plane bisecting the corner, the two meeting there as a picture frame's
    /// mouldings do.
    #[default]
    Miter,
    /// A round profile on the path: a ball at the corner joins the runs.
    Round,
}

/// Where a sweep stops.
#[derive(Clone, Debug, PartialEq)]
pub enum PathEnds {
    /// At the path's ends.
    Path,
    /// Carried straight on past them: `start` back before the first, `end` on after the last.
    Extended { start: f64, end: f64 },
    /// Cut off at a plane (a work plane or an earlier planar face), `offset` on past it; the side
    /// the path starts on is kept.
    To { target: Target, offset: f64 },
}

/// Wind a profile about an axis in its plane, widening by the angle `taper` as it rises.
#[derive(Clone, Debug, PartialEq)]
pub struct Coil {
    pub profile: Profile,
    pub axis: Axis2,
    pub size: CoilSize,
    pub taper: f64,
    pub handed: Handed,
    pub op: Combine,
}

/// How far a coil winds, by any two of pitch (rise per turn), turns and height (the profile's
/// rise in all), or up to a plane.
#[derive(Clone, Debug, PartialEq)]
pub enum CoilSize {
    PitchTurns {
        pitch: f64,
        turns: f64,
    },
    TurnsHeight {
        turns: f64,
        height: f64,
    },
    PitchHeight {
        pitch: f64,
        height: f64,
    },
    /// Wound on until it has passed the plane (a work plane or an earlier planar face), then
    /// cut off there, `offset` on past it.
    To {
        pitch: f64,
        target: Target,
        offset: f64,
    },
}

/// Walls through two or more profiles, matched loop by loop and segment by segment: ruled, or
/// a curvature-continuous blend.
#[derive(Clone, Debug, PartialEq)]
pub struct Loft {
    pub profiles: Vec<Profile>,
    pub kind: LoftKind,
    /// Rails or a centre line shaping a smooth loft.
    pub guides: LoftGuides,
    /// Apex, seams, how the sections line up.
    pub options: forge_ops::LoftOptions,
    pub op: Combine,
}

/// How a sweep, coil or loft combines with the part; None for any other feature.
pub fn op(f: &Feature) -> Option<Combine> {
    match f {
        Feature::Sweep(s) => Some(s.op),
        Feature::Coil(c) => Some(c.op),
        Feature::Loft(l) => Some(l.op),
        _ => None,
    }
}

/// A box round what sweep, coil or loft `i` adds, none if it cuts or cannot be built: without
/// building it (a through cut sizes itself by this, on every regen).
pub(crate) fn reach_of(features: History<'_>, i: usize) -> Option<Box3> {
    let f = &features[i];
    let free = !matches!(f, Feature::Coil(c) if matches!(c.size, CoilSize::To { .. }));
    if free && let Some(b) = SEEN.with(|s| s.borrow().iter().find(|x| x.0 == *f).map(|x| x.1)) {
        return b;
    }
    let b = reach_built(features, i);
    if free {
        remember_reach(f, b);
    }
    b
}

// (asked for each through hole of a regen: a loft's bounds cost something, and building it found them)
thread_local! {
    static SEEN: std::cell::RefCell<Vec<(Feature, Option<Box3>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn remember_reach(f: &Feature, b: Option<Box3>) {
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        if s.iter().any(|x| x.0 == *f) {
            return;
        }
        if s.len() == 16 {
            s.remove(0);
        }
        s.push((f.clone(), b));
    });
}

fn reach_built(features: History<'_>, i: usize) -> Option<Box3> {
    match &features[i] {
        Feature::Sweep(s) if adds(s.op) => {
            let (profile, path) = match s.ends {
                PathEnds::Extended { start, end } => extended(&s.profile, &s.path, start, end, i).ok()?,
                _ => (s.profile.clone(), s.path.clone()),
            };
            Some(path_box(&path).grow(profile_reach(&profile, path.first()?.start())))
        }
        Feature::Coil(c) if adds(c.op) => {
            let winding = |pitch: f64, turns: f64| Winding {
                pitch,
                turns,
                taper: c.taper,
                handed: c.handed,
            };
            let w = match &c.size {
                CoilSize::PitchTurns { pitch, turns } => winding(*pitch, *turns),
                CoilSize::TurnsHeight { turns, height } => winding(height / turns, *turns),
                CoilSize::PitchHeight { pitch, height } => winding(*pitch, height / pitch),
                CoilSize::To {
                    pitch,
                    target,
                    offset,
                    ..
                } => {
                    let w = winding(*pitch, 1.0);
                    winding(*pitch, turns_to(features, i, c, &w, target, *offset).ok()?.0)
                }
            };
            Some(coil_box(&coil_motion(&c.profile, c.axis, &w).ok()?))
        }
        Feature::Loft(l) if adds(l.op) => loft_bounds(&l.profiles, l.kind, &l.guides, &l.options).ok(),
        _ => None,
    }
}

fn adds(op: Combine) -> bool {
    matches!(op, Combine::New | Combine::Add)
}

thread_local! {
    /// The last tools built: a drag rebuilds feature after feature whose own numbers did not move.
    static BUILT: std::cell::RefCell<Vec<(u64, String, Tool)>> = const { std::cell::RefCell::new(Vec::new()) };
    static BUILT_MOST: std::cell::Cell<usize> = const { std::cell::Cell::new(64) };
}

/// What this thread keeps between regens (the tools built, their reach), handed whole to a
/// thread that builds tools for it and back (`take_kept`, `put_kept`): both are memos of pure
/// functions, so which thread holds them changes no answer, only how soon it comes.
pub(crate) struct Kept {
    built: Vec<(u64, String, Tool)>,
    most: usize,
    seen: Vec<(Feature, Option<Box3>)>,
}

pub(crate) fn take_kept() -> Kept {
    Kept {
        built: BUILT.with(|b| std::mem::take(&mut *b.borrow_mut())),
        most: BUILT_MOST.with(|m| m.get()),
        seen: SEEN.with(|s| std::mem::take(&mut *s.borrow_mut())),
    }
}

pub(crate) fn put_kept(k: Kept) {
    BUILT.with(|b| *b.borrow_mut() = k.built);
    BUILT_MOST.with(|m| m.set(k.most));
    SEEN.with(|s| *s.borrow_mut() = k.seen);
}

/// For tests: how many tools this thread keeps (0: none), and forgets those it has.
pub fn tools_kept(most: usize) {
    BUILT_MOST.with(|m| m.set(most));
    BUILT.with(|b| b.borrow_mut().clear());
}

/// The tool of sweep, coil or loft `i` (its solid empty unless `build`). One that reads nothing but its own numbers
/// and id is a function of them, so an earlier build of them is the answer, its surfaces the same ones
/// (`ssi::searched` then knows them too): research/drag-speed. Its numbers by their debug text, which prints every
/// field and tells any two floats apart, a zero's sign too.
pub(crate) fn tool_of(features: History<'_>, i: usize, build: bool) -> Result<Tool, RegenError> {
    let id = features.id(i);
    let f = &features[i];
    let own = build
        && match f {
            Feature::Sweep(s) => !matches!(s.ends, PathEnds::To { .. }),
            Feature::Coil(c) => !matches!(c.size, CoilSize::To { .. }),
            _ => true,
        };
    if !own {
        return build_tool(features, i, build);
    }
    let text = format!("{f:?}");
    let found = BUILT.with(|b| {
        let b = b.borrow();
        b.iter().find(|e| e.0 == id && e.1 == text).map(|e| e.2.clone())
    });
    if let Some(t) = found {
        return Ok(t);
    }
    let t = build_tool(features, i, build)?;
    let most = BUILT_MOST.with(|m| m.get());
    BUILT.with(|b| {
        let mut b = b.borrow_mut();
        if b.len() >= most && !b.is_empty() {
            b.remove(0);
        }
        if most > 0 {
            b.push((id, text, t.clone()));
        }
    });
    Ok(t)
}

fn build_tool(features: History<'_>, i: usize, build: bool) -> Result<Tool, RegenError> {
    let id = features.id(i);
    match &features[i] {
        Feature::Sweep(s) => {
            let (profile, path) = match s.ends {
                PathEnds::Extended { start, end } => extended(&s.profile, &s.path, start, end, i)?,
                _ => (s.profile.clone(), s.path.clone()),
            };
            let corners = forge_ops::sweep_corners(&path);
            let (body, shape) = if corners.is_empty() {
                smooth(i, id, &profile, &path, build)?
            } else {
                cornered(i, id, s.corners, &profile, &path, &corners, build)?
            };
            let base = (body, s.op, shape);
            match &s.ends {
                PathEnds::To { target, offset } => {
                    let start = path[0].start();
                    let reach = path_box(&path).grow(profile_reach(&profile, start));
                    trim(features, i, base, target, *offset, start, reach, build)
                }
                _ => Ok(base),
            }
        }
        Feature::Coil(c) => {
            let err = |error| RegenError::Coil { feature: i, error };
            let winding = |pitch: f64, turns: f64| Winding {
                pitch,
                turns,
                taper: c.taper,
                handed: c.handed,
            };
            let w = match c.size {
                CoilSize::PitchTurns { pitch, turns } => winding(pitch, turns),
                CoilSize::TurnsHeight { turns, height } => winding(height / turns, turns),
                CoilSize::PitchHeight { pitch, height } => winding(pitch, height / pitch),
                CoilSize::To { pitch, .. } => winding(pitch, 1.0),
            };
            let (w, cut) = match &c.size {
                CoilSize::To { target, offset, .. } => {
                    let (turns, plane) = turns_to(features, i, c, &w, target, *offset)?;
                    (winding(w.pitch, turns), Some(plane))
                }
                _ => (w, None),
            };
            let m = coil_motion(&c.profile, c.axis, &w).map_err(err)?;
            let shape = coil_shape(&m);
            let body = if build {
                coil(&c.profile, c.axis, &w, id).map_err(err)?
            } else {
                Body::new()
            };
            let base = (body, c.op, shape);
            match cut {
                Some((at, z)) => {
                    let reach = coil_box(&m);
                    let start = m.frame.origin;
                    cut_at((i, features.id(i)), base, at, z, start, reach, build)
                }
                None => Ok(base),
            }
        }
        Feature::Loft(l) => {
            let err = |error| RegenError::Loft { feature: i, error };
            let (body, bounds) = if build {
                loft_and_bounds(&l.profiles, l.kind, &l.guides, &l.options, id).map_err(err)?
            } else {
                (
                    Body::new(),
                    loft_bounds(&l.profiles, l.kind, &l.guides, &l.options).map_err(err)?,
                )
            };
            if adds(l.op) {
                remember_reach(&features[i], Some(bounds));
            }
            Ok((body, l.op, Shape::Brep(bounds)))
        }
        _ => unreachable!("only sweeps, coils and lofts"),
    }
}

/// The path carried straight on `start` before it and `end` after it, the profile moved back
/// with it.
fn extended(
    profile: &Profile,
    path: &[PathSeg],
    start: f64,
    end: f64,
    i: usize,
) -> Result<(Profile, Vec<PathSeg>), RegenError> {
    if !(start >= 0.0 && end >= 0.0 && start.is_finite() && end.is_finite()) {
        return Err(RegenError::Extent {
            feature: i,
            error: ExtentError::BadSize,
        });
    }
    let (Some(first), Some(last)) = (path.first(), path.last()) else {
        return Err(RegenError::Sweep {
            feature: i,
            error: forge_ops::SweepError::EmptyPath,
        });
    };
    let mut out = Vec::with_capacity(path.len() + 2);
    let mut profile = profile.clone();
    if start > tol::LINEAR {
        let (p, t) = (first.start(), first.direction(0.0));
        profile.plane = profile.plane.with_origin(profile.plane.origin - t * start);
        out.push(PathSeg::Line {
            a: p - t * start,
            b: p,
        });
    }
    out.extend(path.iter().cloned());
    if end > tol::LINEAR {
        let (p, t) = (last.end(), last.direction(1.0));
        out.push(PathSeg::Line { a: p, b: p + t * end });
    }
    Ok((profile, out))
}

/// Ends, directions and boxes of path pieces.
trait PathPoints {
    fn start(&self) -> Point3;
    fn end(&self) -> Point3;
    /// Unit direction of travel at fraction t.
    fn direction(&self, t: f64) -> Vec3;
}

impl PathPoints for PathSeg {
    fn start(&self) -> Point3 {
        match *self {
            PathSeg::Spline(ref c) => c.ends().0,
            PathSeg::Line { a, .. } => a,
            PathSeg::Arc { circle, start, .. } => circle.eval(start),
        }
    }
    fn end(&self) -> Point3 {
        match *self {
            PathSeg::Spline(ref c) => c.ends().1,
            PathSeg::Line { b, .. } => b,
            PathSeg::Arc { circle, start, sweep } => circle.eval(start + sweep),
        }
    }
    fn direction(&self, t: f64) -> Vec3 {
        let d = match *self {
            PathSeg::Spline(ref c) => {
                let r = c.domain();
                c.deriv(r.lo + r.width() * t).d1
            }
            PathSeg::Line { a, b } => b - a,
            PathSeg::Arc { circle, start, sweep } => circle.deriv(start + sweep * t).d1 * sweep,
        };
        d.normalize().map_or(Vec3::Z, |u| u.get())
    }
}

fn path_box(path: &[PathSeg]) -> Box3 {
    path.iter().fold(Box3::EMPTY, |b, s| {
        b.hull(&match *s {
            PathSeg::Spline(ref c) => c.bbox(c.domain()),
            PathSeg::Line { a, b } => Box3::from_points([a, b]),
            PathSeg::Arc { circle, start, sweep } => circle.bbox(forge_math::Interval::new(
                start.min(start + sweep),
                start.max(start + sweep),
            )),
        })
    })
}

/// How far the profile reaches from the point `at` of its plane.
fn profile_reach(profile: &Profile, at: Point3) -> f64 {
    profile
        .loops
        .iter()
        .flat_map(|l| l.segments.iter().flat_map(|(s, _)| s.samples(16)))
        .map(|q| profile.plane.plane_point(q).distance(at))
        .fold(0.0, f64::max)
        // a chord of 16 samples sags at most r (1 - cos(pi/16)) < r / 50
        * 1.02
}

enum Apart {
    Meet,
    Boolean(forge_bool::BoolError),
}

/// Whether a path of lines and arcs keeps its swept solid clear of itself, decided once
/// (research/sweep-spec DESIGN.md §3.3). The solid is the union of its pieces, a prism per line
/// and a solid of revolution per arc; it runs into itself exactly where two pieces that are not
/// neighbours share a point (neighbours share only their common section: `TooTight` keeps each
/// bend's section clear of its axis). A pair whose boxes (the piece's path, grown by the profile's
/// reach) or whose capsules (round the piece's path: its segment, or an arc's chords grown by
/// their sagitta, each grown by the reach) are apart shares nothing; any other pair is
/// intersected by the boolean.
fn pieces_apart(profile: &Profile, path: &[PathSeg], stretches: &[Stretch], id: u64) -> Result<(), Apart> {
    let n = path.len();
    if n < 3 {
        return Ok(());
    }
    let reach = profile_reach(profile, profile.plane.origin);
    let boxes: Vec<Box3> = path
        .iter()
        .map(|s| path_box(std::slice::from_ref(s)).grow(reach))
        .collect();
    // each piece lies within capsules round its path: a line's own segment, an arc's chords of
    // eighths with their sagitta, each grown by the profile's reach
    let capsules: Vec<Vec<(Point3, Point3, f64)>> = path
        .iter()
        .map(|s| match *s {
            PathSeg::Line { a, b } => vec![(a, b, reach)],
            PathSeg::Arc { circle, start, sweep } => {
                let m = 8;
                let step = sweep / m as f64;
                let sag = circle.radius * (1.0 - dmath::cos(0.5 * step));
                (0..m)
                    .map(|k| {
                        let t = start + step * k as f64;
                        (circle.eval(t), circle.eval(t + step), reach + sag)
                    })
                    .collect()
            }
            PathSeg::Spline(_) => Vec::new(),
        })
        .collect();
    let clear = |i: usize, j: usize| {
        capsules[i].iter().all(|&(a, b, r)| {
            capsules[j]
                .iter()
                .all(|&(c, d, q)| segment_distance(a, b, c, d) > r + q)
        })
    };
    let mut solids: Vec<Option<Body>> = vec![None; n];
    let mut solid = |k: usize| -> Option<Body> {
        if solids[k].is_none() {
            // (the sweep's profile splits a circle in two under one id: the piece's own ids, here
            // only to name its throwaway faces, are numbered afresh)
            let at = |plane: forge_math::Frame| {
                let mut k = 0u64;
                Profile {
                    plane,
                    loops: profile
                        .loops
                        .iter()
                        .map(|l| forge_ops::ProfileLoop {
                            segments: l
                                .segments
                                .iter()
                                .map(|(s, _)| {
                                    k += 1;
                                    (s.clone(), k)
                                })
                                .collect(),
                        })
                        .collect(),
                }
            };
            solids[k] = match stretches[k] {
                Stretch::Straight { plane, length } => forge_ops::extrude(&at(plane), length, id).ok(),
                Stretch::Bend { plane, axis, angle } => {
                    let in_plane =
                        |v: Vec3| forge_math::Vec2::new(v.dot(plane.x().get()), v.dot(plane.y().get()));
                    let o = in_plane(axis.origin - plane.origin);
                    let a2 = Axis2 {
                        origin: Point2::new(o.x, o.y),
                        dir: in_plane(axis.z().get()),
                    };
                    forge_ops::revolve(&at(plane), a2, angle, id).ok()
                }
                Stretch::Along { .. } => None,
            };
        }
        solids[k].clone()
    };
    for i in 0..n {
        for j in i + 2..n {
            if !boxes[i].overlaps(&boxes[j]) || clear(i, j) {
                continue;
            }
            let (Some(a), Some(b)) = (solid(i), solid(j)) else {
                // a piece that will not build alone (the swept body was made, so its section is
                // sound): say they meet rather than guess
                return Err(Apart::Meet);
            };
            let both = forge_bool::boolean(&a, &b, Op::Intersect, id ^ 0x5e1f).map_err(Apart::Boolean)?;
            if both.face_ids().next().is_some() {
                return Err(Apart::Meet);
            }
        }
    }
    Ok(())
}

/// The least distance between segments `ab` and `cd`, less a part in 1e9 of their size so that
/// rounding keeps it a lower bound: the closest pair of parameters, clamped (Ericson, Real-Time
/// Collision Detection, 5.1.9).
fn segment_distance(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    let (d1, d2, r) = (b - a, d - c, a - c);
    let (aa, ee, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let (s, t) = if aa <= 0.0 && ee <= 0.0 {
        (0.0, 0.0)
    } else if aa <= 0.0 {
        (0.0, (f / ee).clamp(0.0, 1.0))
    } else {
        let cc = d1.dot(r);
        if ee <= 0.0 {
            ((-cc / aa).clamp(0.0, 1.0), 0.0)
        } else {
            let bb = d1.dot(d2);
            let den = aa * ee - bb * bb;
            let mut s = if den > 0.0 {
                ((bb * f - cc * ee) / den).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (bb * s + f) / ee;
            if t < 0.0 {
                t = 0.0;
                s = (-cc / aa).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((bb - cc) / aa).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    let gap = ((a + d1 * s) - (c + d2 * t)).length();
    gap - 1e-9 * (aa.sqrt() + ee.sqrt() + r.length())
}

/// A sweep's solid: its stretches' prisms and solids of revolution, together.
fn sweep_shape(profile: &Profile, stretches: &[Stretch]) -> Shape {
    let segs: std::sync::Arc<[Seg2]> = profile
        .loops
        .iter()
        .flat_map(|l| l.segments.iter().map(|(s, _)| seg2(s)))
        .collect();
    let reach = profile
        .loops
        .iter()
        .flat_map(|l| l.segments.iter().flat_map(|(s, _)| s.samples(16)))
        .map(|q| q.to_vec().length())
        .fold(0.0, f64::max);
    let mut parts = stretches.iter().map(|s| match *s {
        // no analytic test: its B-rep decides inside a box round it
        Stretch::Along { ref spine, plane } => {
            let o = plane.origin.to_vec().length();
            Shape::Brep(spine.bbox().grow(1.05 * (reach + o) + 1e-3))
        }
        Stretch::Straight { plane, length } => Shape::Prism {
            frame: plane,
            segs: segs.clone(),
            lo: 0.0,
            hi: length,
        },
        Stretch::Bend { plane, axis, angle } => {
            let in_plane = |v: Vec3| forge_math::Vec2::new(v.dot(plane.x().get()), v.dot(plane.y().get()));
            let o = in_plane(axis.origin - plane.origin);
            Shape::Revolved {
                frame: axis,
                origin: Point2::new(o.x, o.y),
                dir: in_plane(axis.z().get()),
                perp: in_plane(axis.x().get()),
                segs: segs.clone(),
                angle: Some(angle),
            }
        }
    });
    let first = parts.next().expect("a path has a stretch");
    let rest: Vec<(Op, Shape)> = parts.map(|p| (Op::Union, p)).collect();
    if rest.is_empty() {
        first
    } else {
        Shape::Csg {
            first: Box::new(first),
            rest,
        }
    }
}

pub(crate) fn coil_shape(m: &forge_ops::Wound) -> Shape {
    let segs = m
        .sections
        .iter()
        .zip(&m.curves)
        .map(|(s, curve)| match (*s, curve) {
            (_, Some(c)) => Seg2::Curve(c.clone()),
            (Section::Line { a, b }, _) => Seg2::Line { a, b },
            (Section::Arc { c, r, start, sweep }, _) => Seg2::Arc { c, r, start, sweep },
        })
        .collect();
    let (rr, hh) = wound_extents(m);
    Shape::Coil {
        frame: m.frame,
        segs,
        a: m.a,
        b: m.b,
        angle: m.angle,
        r: rr,
        h: hh,
    }
}

/// The (r, h) extents of a coil's profile, curves and all.
fn wound_extents(m: &forge_ops::Wound) -> ((f64, f64), (f64, f64)) {
    let ((mut r0, mut r1), (mut h0, mut h1)) = extents(&m.sections);
    for c in m.curves.iter().flatten() {
        let b = c.bbox(c.domain());
        (r0, r1) = (r0.min(b.x.lo), r1.max(b.x.hi));
        (h0, h1) = (h0.min(b.y.lo), h1.max(b.y.hi));
    }
    ((r0, r1), (h0, h1))
}

/// The (r, h) extents of a profile's sections.
fn extents(sections: &[Section]) -> ((f64, f64), (f64, f64)) {
    sections.iter().fold(
        (
            (f64::INFINITY, f64::NEG_INFINITY),
            (f64::INFINITY, f64::NEG_INFINITY),
        ),
        |(r, h), s| {
            let (sr, sh) = s.extent();
            ((r.0.min(sr.0), r.1.max(sr.1)), (h.0.min(sh.0), h.1.max(sh.1)))
        },
    )
}

/// A box holding the whole coil.
fn coil_box(m: &forge_ops::Wound) -> Box3 {
    let ((_, r1), (h0, h1)) = wound_extents(m);
    let r = r1 + (m.a * m.angle).max(0.0);
    let rise = m.b * m.angle;
    let (lo, hi) = (h0 + rise.min(0.0), h1 + rise.max(0.0));
    let f = m.frame;
    Box3::from_points(
        [-r, r]
            .into_iter()
            .flat_map(|x| [-r, r].into_iter().flat_map(move |y| [lo, hi].map(|z| (x, y, z))))
            .map(|(x, y, z)| f.point_to_world(Point3::new(x, y, z))),
    )
}

/// The plane a target names, its normal turned away from `from`, moved `offset` on along it.
fn target_plane(
    features: History<'_>,
    i: usize,
    target: &Target,
    offset: f64,
    from: Point3,
) -> Result<(Point3, UnitVec3), RegenError> {
    let f = crate::extent::plane(features, i, target)?;
    let z = if f.z().dot(f.origin - from) > 0.0 {
        f.z()
    } else {
        -f.z()
    };
    let at = f.origin + z * offset;
    if z.dot(at - from) <= tol::LINEAR {
        return Err(RegenError::Extent {
            feature: i,
            error: ExtentError::NotAhead,
        });
    }
    Ok((at, z))
}

#[allow(clippy::too_many_arguments)]
fn trim(
    features: History<'_>,
    i: usize,
    base: Tool,
    target: &Target,
    offset: f64,
    start: Point3,
    reach: Box3,
    build: bool,
) -> Result<Tool, RegenError> {
    let (at, z) = target_plane(features, i, target, offset, start)?;
    cut_at((i, features.id(i)), base, at, z, start, reach, build)
}

/// The tool `base` (lying in `reach`) kept on the near side of the plane through `at` square to
/// `z`.
/// `(i, id)`: the feature's place and its id.
fn cut_at(
    (i, id): (usize, u64),
    base: Tool,
    at: Point3,
    z: UnitVec3,
    start: Point3,
    reach: Box3,
    build: bool,
) -> Result<Tool, RegenError> {
    let corners: Vec<Point3> = [reach.x.lo, reach.x.hi]
        .into_iter()
        .flat_map(|x| {
            [reach.y.lo, reach.y.hi]
                .into_iter()
                .flat_map(move |y| [reach.z.lo, reach.z.hi].map(|w| Point3::new(x, y, w)))
        })
        .collect();
    if corners.iter().all(|&p| z.dot(p - at) < 0.0) {
        return Err(RegenError::Extent {
            feature: i,
            error: ExtentError::NeverHits,
        });
    }
    let mut pts = corners;
    pts.push(start);
    let keep = crate::upto::near_box(at, z, &pts);
    let (kb, _, ks) = tool(i, id + 2_000_000, &keep, build)?;
    let shape = match base.2.clone() {
        Shape::Csg { first, mut rest } => {
            rest.push((Op::Intersect, ks.clone()));
            Shape::Csg { first, rest }
        }
        plain => Shape::Csg {
            first: Box::new(plain),
            rest: vec![(Op::Intersect, ks.clone())],
        },
    };
    if !build {
        return Ok((Body::new(), base.1, shape));
    }
    let body = forge_bool::nary_with(
        &[&base.0, &kb],
        &[Op::Intersect],
        Some(&[base.2, ks]),
        None,
        1,
        cut_root(i + 2_000_000),
    )
    .map_err(|error| RegenError::Boolean { feature: i, error })?;
    Ok((body, base.1, shape))
}

/// Turns enough for a coil to pass wholly beyond the target plane, and that plane.
fn turns_to(
    features: History<'_>,
    i: usize,
    c: &Coil,
    w: &Winding,
    target: &Target,
    offset: f64,
) -> Result<(f64, (Point3, UnitVec3)), RegenError> {
    let m = coil_motion(&c.profile, c.axis, w).map_err(|error| RegenError::Coil { feature: i, error })?;
    let (at, z) = target_plane(features, i, target, offset, m.frame.origin)?;
    let ((r0, r1), (h0, h1)) = extents(&m.sections);
    // the side of the plane: at least d0 + rate u at angle u, for each point of the profile
    let ax = m.frame.z();
    let along = z.dot(ax.get());
    let across = (1.0 - along * along).max(0.0).sqrt();
    let base = z.dot(m.frame.origin - at);
    let worst = |h: f64, r: f64| base + along * h - across * r;
    // the profile starts short of the plane, and the coil must get past it
    if base + along.max(0.0) * h1 + along.min(0.0) * h0 + across * r1 >= -tol::LINEAR {
        return Err(RegenError::Extent {
            feature: i,
            error: ExtentError::NotAhead,
        });
    }
    let rate = along * m.b - across * m.a.abs();
    if rate <= 0.0 {
        return Err(RegenError::Extent {
            feature: i,
            error: ExtentError::NeverHits,
        });
    }
    let start = worst(if along >= 0.0 { h0 } else { h1 }, r1.max(r0));
    // past the plane by a margin, with the end section wholly beyond it
    let angle = -start / rate + 0.25;
    Ok((angle / dmath::TAU, (at, z)))
}

/// A sweep along a tangent-continuous path: its body (if `build`) and its analytic solid.
fn smooth(
    i: usize,
    id: u64,
    profile: &Profile,
    path: &[PathSeg],
    build: bool,
) -> Result<(Body, Shape), RegenError> {
    let err = |error| RegenError::Sweep { feature: i, error };
    let (prepared, stretches) = sweep_stretches(profile, path).map_err(err)?;
    let shape = sweep_shape(&prepared, &stretches);
    let body = if build && path.iter().all(|p| !matches!(p, PathSeg::Spline(_))) {
        let body = sweep_unchecked(profile, path, id).map_err(err)?;
        pieces_apart(&prepared, path, &stretches, id).map_err(|e| match e {
            Apart::Meet => err(forge_ops::SweepError::SelfIntersecting),
            Apart::Boolean(error) => RegenError::Boolean { feature: i, error },
        })?;
        body
    } else if build {
        // a spline's piece has no closed form: the sampled test (DESIGN.md §3.3)
        sweep(profile, path, id).map_err(err)?
    } else {
        Body::new()
    };
    Ok((body, shape))
}

/// A sweep whose path turns corners (`corners`: each piece that starts one, its point, the
/// tangents in and out): each run between corners swept on its own, the profile carried to the
/// next run's start turned about the corner (the turn that takes the tangent in to the tangent
/// out), and the runs joined there. Mitred: each run carried straight on past its corners and cut
/// at the plane bisecting each, so neighbours meet in one face that both cross alike; a run that
/// meets any other but there is the path running into itself. Round: a ball at each corner.
///
/// Names: the first run's as a sweep of its pieces alone, the last run's end cap the sweep's end;
/// every other name of a later run moved off by its run (`salted`).
fn cornered(
    i: usize,
    id: u64,
    mode: crate::Corners,
    profile: &Profile,
    path: &[PathSeg],
    corners: &[(usize, Point3, UnitVec3, UnitVec3)],
    build: bool,
) -> Result<(Body, Shape), RegenError> {
    use forge_geom::{Plane, Surface};
    use forge_math::Frame;
    let err = |error| RegenError::Sweep { feature: i, error };
    let be = |error| RegenError::Boolean { feature: i, error };
    let reach = profile_reach(profile, path[0].start());
    // a round corner: the profile one circle centred on the path, the ball its radius
    let ball = match mode {
        crate::Corners::Miter => None,
        crate::Corners::Round => {
            let round = match profile.loops.as_slice() {
                [l] => match l.segments.as_slice() {
                    [(forge_ops::Segment::Circle { center, radius, .. }, _)] => {
                        (profile.plane.plane_point(*center).distance(path[0].start()) <= tol::LINEAR)
                            .then_some(*radius)
                    }
                    _ => None,
                },
                _ => None,
            };
            Some(round.ok_or(err(forge_ops::SweepError::RoundCorner { index: corners[0].0 }))?)
        }
    };
    // how far each run is carried on past a corner: past where the bisecting plane leaves the
    // profile, which lies within `reach` of the path
    let mut past = Vec::with_capacity(corners.len());
    for &(k, _, t0, t1) in corners {
        let (c, s) = (t0.dot(t1), t0.cross(t1).length());
        if 1.0 + c <= 1e-3 {
            // turning back on itself: no plane between the runs
            return Err(err(forge_ops::SweepError::Kink { index: k }));
        }
        let tan_half = s / (1.0 + c);
        past.push(1.1 * reach * tan_half + 0.1 * reach + 1e3 * tol::LINEAR);
    }
    let mut bounds = vec![0];
    bounds.extend(corners.iter().map(|c| c.0));
    bounds.push(path.len());
    let n = bounds.len() - 1;
    // the profile at each run's start, carried along the runs and turned at the corners
    let mut starts = vec![profile.clone()];
    for r in 0..n - 1 {
        let (prep, end) = forge_ops::sweep_end(&starts[r], &path[bounds[r]..bounds[r + 1]]).map_err(err)?;
        let (_, c, t0, t1) = corners[r];
        let Some(axis) = t0.cross(t1).normalize() else {
            return Err(err(forge_ops::SweepError::Kink { index: corners[r].0 }));
        };
        let (cos, sin) = (t0.dot(t1), t0.cross(t1).length());
        let a = axis.get();
        let turn = |v: Vec3| v * cos + a.cross(v) * sin + a * (a.dot(v) * (1.0 - cos));
        let plane = Frame::from_axes(
            c + turn(end.origin - c),
            turn(end.x().get()),
            turn(end.y().get()),
            turn(end.z().get()),
        )
        .ok_or(err(forge_ops::SweepError::Frame { index: corners[r].0 }))?;
        starts.push(Profile {
            plane,
            loops: prep.loops,
        });
    }
    let all = path_box(path).grow(reach + past.iter().fold(0.0, |m: f64, &p| m.max(p)) + 1.0);
    let shape = Shape::Brep(all);
    if !build {
        return Ok((Body::new(), shape));
    }
    let root = forge_topo::Name::feature(id);
    let mut runs = Vec::with_capacity(n);
    for r in 0..n {
        let mut pieces: Vec<PathSeg> = path[bounds[r]..bounds[r + 1]].to_vec();
        let mut prof = starts[r].clone();
        if ball.is_none() && r > 0 {
            // carried back before the corner it starts at
            let l = past[r - 1];
            let t = pieces[0].direction(0.0);
            prof.plane = prof.plane.with_origin(prof.plane.origin - t * l);
            match pieces[0] {
                PathSeg::Line { ref mut a, .. } => *a = *a - t * l,
                _ => {
                    let p = pieces[0].start();
                    pieces.insert(0, PathSeg::Line { a: p - t * l, b: p });
                }
            }
        }
        if ball.is_none() && r + 1 < n {
            let l = past[r];
            let last = pieces.len() - 1;
            let t = pieces[last].direction(1.0);
            match pieces[last] {
                PathSeg::Line { ref mut b, .. } => *b += t * l,
                _ => {
                    let p = pieces[last].end();
                    pieces.push(PathSeg::Line { a: p, b: p + t * l });
                }
            }
        }
        let mut body = sweep(&prof, &pieces, id).map_err(err)?;
        if ball.is_none() {
            // cut at the plane bisecting each corner it is carried past
            let cut = |body: &Body, k: usize, keep_plus: bool, n: u64| -> Result<Body, RegenError> {
                let (_, c, t0, t1) = corners[k];
                let m = (t0.get() + t1.get()).normalize().expect("not turning back");
                // the side taken off, near the corner only: a plane's half is the side its
                // normal points to, so the normal points away from the side kept
                let off = if keep_plus { -m } else { m };
                let near = Box3::from_points([c, c]).grow(reach + past[k] + 1.0);
                let surface = Surface::Plane(Plane::new(Frame::from_z(c, off)));
                let (h, plus_in) = crate::bodies::half(&surface, &near, (i, crate::bodies::bool_id(id, n)))?;
                debug_assert!(plus_in, "a plane's half is its normal's side");
                crate::combined(body, &h, Op::Subtract, crate::bodies::bool_id(id, n + 1)).map_err(be)
            };
            if r > 0 {
                body = cut(&body, r - 1, true, 100 + 4 * r as u64)?;
            }
            if r + 1 < n {
                body = cut(&body, r, false, 102 + 4 * r as u64)?;
            }
        }
        if r > 0 {
            let end = forge_ops::roles::end(root);
            let last = r + 1 == n;
            body = crate::bodies::renamed(&body, |x| {
                if last && x == end {
                    x
                } else {
                    crate::bodies::salted(x, "run", r as u64)
                }
            });
        }
        runs.push(body);
    }
    let volume = |b: &Body| forge_topo::mass::mass(b).map_or(f64::NAN, |m| m.volume);
    let total: f64 = runs.iter().map(volume).sum();
    let mut out = runs[0].clone();
    for (r, run) in runs.iter().enumerate().skip(1) {
        out =
            crate::combined(&out, run, Op::Union, crate::bodies::bool_id(id, 300 + r as u64)).map_err(be)?;
    }
    match ball {
        None => {
            // mitred runs meet only in their shared faces: else the path ran into itself
            let gap = (volume(&out) - total).abs();
            if gap.is_nan() || gap > 1e-6 * total {
                return Err(err(forge_ops::SweepError::SelfIntersecting));
            }
        }
        Some(radius) => {
            for (k, &(_, c, _, _)) in corners.iter().enumerate() {
                let b = crate::ball_body(
                    &Frame::from_z(c, UnitVec3::Z),
                    radius,
                    crate::bodies::bool_id(id, 400 + k as u64),
                )
                .map_err(|error| RegenError::Revolve { feature: i, error })?;
                out = crate::combined(&out, &b, Op::Union, crate::bodies::bool_id(id, 500 + k as u64))
                    .map_err(be)?;
            }
        }
    }
    Ok((out, shape))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suite;
    use forge_bool::{Index, Member, Where};
    use forge_math::rng::Rng;

    /// The analytic coil and sweep agree with their B-reps wherever they answer, and answer
    /// most points.
    #[test]
    fn coil_and_sweep_shapes_agree_with_their_tools() {
        let mut r = Rng::new(91);
        for name in ["sweep", "coil"] {
            let part = suite::part(name).expect("a suite part");
            let (mut answered, mut near) = (0, 0);
            for i in 0..part.features.len() {
                if op(&part.features[i]).is_none() {
                    continue;
                }
                let (body, _, sh) =
                    tool_of(crate::History::new(&part.features, None), i, true).expect("builds");
                let index = Index::new(&body);
                let b = index.bbox.grow(1.0);
                for _ in 0..3000 {
                    let p = Point3::new(
                        r.range(b.x.lo, b.x.hi),
                        r.range(b.y.lo, b.y.hi),
                        r.range(b.z.lo, b.z.hi),
                    );
                    let want = match sh.member(p, 1e-4) {
                        Member::Near => {
                            near += 1;
                            continue;
                        }
                        Member::In => Where::Inside,
                        Member::Out => Where::Outside,
                    };
                    answered += 1;
                    assert_eq!(index.classify(p), want, "{name} feature {i} at {p:?}");
                }
            }
            assert!(answered > 20 * near, "{name}: {answered} answered, {near} near");
        }
    }
}

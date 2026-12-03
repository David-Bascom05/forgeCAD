//! The planar arrangement of a sketch's curves: every line, arc and circle split where it meets
//! another (crossing, touching, or an end landing on it), dangling pieces dropped, and the faces
//! the rest bound traced. A face is picked by a point inside it (`region_at`), so overlapping
//! geometry, which `profiles` refuses, still gives the region a person points at.
//!
//! Lines, arcs and circles are cut exactly where they meet. Splines and ellipses take part whole:
//! closed, as a loop of their own; open, as one piece between their ends. One that crosses
//! another curve away from its ends is `CrossesSpline` (there is no exact cut for it yet). Two
//! curves lying along each other (collinear lines, arcs of one circle) overlapping is `Overlap`.
//!
//! A piece of a cut curve keeps the curve's id in its low bits; the k-th piece (from the curve's
//! start, k > 0) carries k in bits 48..62 and `CUT` (bit 63), apart from the pieces `profile`
//! makes of a kinked curve; the first piece has the curve's own id, so its faces are named as
//! the whole curve's are.

use crate::sketch::{Entity, EntityId, Sketch};
use forge_math::{Point2, dmath, tol};
use forge_ops::{Profile, ProfileError, ProfileLoop, Segment};

#[derive(Clone, Debug, PartialEq)]
pub enum RegionError {
    /// No curve bounds anything.
    Empty,
    /// The point lies in no closed face of the sketch.
    Outside {
        at: Point2,
    },
    /// A spline or ellipse crosses another curve away from its ends.
    CrossesSpline {
        spline: EntityId,
        other: EntityId,
    },
    /// Two curves lie along each other over a stretch.
    Overlap {
        a: EntityId,
        b: EntityId,
    },
    Degenerate {
        entity: EntityId,
    },
    Profile(ProfileError),
}

/// A curve of the sketch as it takes part.
#[derive(Clone, Debug)]
enum Curve {
    Line {
        a: Point2,
        b: Point2,
    },
    /// From angle `start`, turning `sweep` (signed); a circle's sweep is a whole turn.
    Round {
        c: Point2,
        r: f64,
        start: f64,
        sweep: f64,
        whole: bool,
    },
    /// Taken whole.
    Rigid(Segment),
}

/// One piece of the arrangement: a segment, its id, its ends' vertices, its tangents leaving
/// each end and its curvature there (signed, + turning left, as run forward).
#[derive(Clone, Debug)]
struct Piece {
    seg: Segment,
    id: u64,
    ends: [usize; 2],
    /// The direction leaving `ends[0]` forward and leaving `ends[1]` backward, as angles.
    leave: [f64; 2],
    /// Curvature leaving each end that way.
    bend: [f64; 2],
}

fn on_round(c: Point2, r: f64, a: f64) -> Point2 {
    let (s, k) = dmath::sin_cos(a);
    Point2::new(c.x + r * k, c.y + r * s)
}

fn angle(v: (f64, f64)) -> f64 {
    dmath::wrap_tau(dmath::atan2(v.1, v.0))
}

impl Curve {
    fn len(&self) -> f64 {
        match self {
            Curve::Line { a, b } => a.distance(*b),
            Curve::Round { r, sweep, .. } => r * sweep.abs(),
            Curve::Rigid(_) => 0.0,
        }
    }

    /// The parameter (a line's 0..1, a round's turn from its start, 0..|sweep|) of a point on
    /// its carrier, if it lies within the curve (a hair either side).
    fn param(&self, p: Point2) -> Option<f64> {
        let eps = tol::LINEAR;
        match *self {
            Curve::Line { a, b } => {
                let (u, w) = (b - a, p - a);
                let uu = u.dot(u).max(1e-300);
                let t = w.dot(u) / uu;
                let l = uu.sqrt();
                (t * l >= -eps && (t - 1.0) * l <= eps).then_some(t.clamp(0.0, 1.0))
            }
            Curve::Round {
                c,
                r,
                start,
                sweep,
                whole,
            } => {
                let a = dmath::atan2(p.y - c.y, p.x - c.x);
                let d = if sweep >= 0.0 {
                    dmath::wrap_tau(a - start)
                } else {
                    dmath::wrap_tau(start - a)
                };
                if whole {
                    return Some(d);
                }
                if d * r <= sweep.abs() * r + eps {
                    Some(d.min(sweep.abs()))
                } else if (dmath::TAU - d) * r <= eps {
                    Some(0.0)
                } else {
                    None
                }
            }
            Curve::Rigid(_) => None,
        }
    }

    fn point(&self, t: f64) -> Point2 {
        match *self {
            Curve::Line { a, b } => a.lerp(b, t),
            Curve::Round {
                c, r, start, sweep, ..
            } => on_round(c, r, start + sweep.signum() * t),
            Curve::Rigid(ref s) => s.start(),
        }
    }

    /// The piece between two parameters.
    fn piece(&self, t0: f64, t1: f64) -> Segment {
        match *self {
            Curve::Line { .. } => Segment::Line {
                a: self.point(t0),
                b: self.point(t1),
            },
            Curve::Round {
                c, r, start, sweep, ..
            } => Segment::Arc {
                center: c,
                radius: r,
                start: start + sweep.signum() * t0,
                sweep: sweep.signum() * (t1 - t0),
            },
            Curve::Rigid(ref s) => s.clone(),
        }
    }

    /// Where the carriers (a line's whole line, a round's whole circle) meet.
    fn meets(&self, o: &Curve) -> Vec<Point2> {
        match (self, o) {
            (Curve::Line { a, b }, Curve::Line { a: p, b: q }) => {
                let (u, v) = (*b - *a, *q - *p);
                let den = u.x * v.y - u.y * v.x;
                if den.abs() <= 1e-12 * (u.length() * v.length()).max(1e-300) {
                    return vec![];
                }
                let w = *p - *a;
                let t = (w.x * v.y - w.y * v.x) / den;
                vec![a.lerp(*b, t)]
            }
            (Curve::Line { a, b }, Curve::Round { c, r, .. })
            | (Curve::Round { c, r, .. }, Curve::Line { a, b }) => {
                let u = *b - *a;
                let uu = u.dot(u).max(1e-300);
                let w = *a - *c;
                let (bq, cq) = (2.0 * w.dot(u), w.dot(w) - r * r);
                let disc = bq * bq - 4.0 * uu * cq;
                // a touch: the line within the tolerance of the circle
                let near = (w.x * u.y - w.y * u.x).abs() / uu.sqrt();
                if disc < 0.0 && (near - r).abs() > tol::LINEAR {
                    return vec![];
                }
                let s = disc.max(0.0).sqrt();
                if s == 0.0 {
                    return vec![a.lerp(*b, -bq / (2.0 * uu))];
                }
                [-1.0, 1.0]
                    .map(|g| a.lerp(*b, (-bq + g * s) / (2.0 * uu)))
                    .to_vec()
            }
            (Curve::Round { c: c0, r: r0, .. }, Curve::Round { c: c1, r: r1, .. }) => {
                let d = *c1 - *c0;
                let l = d.length();
                if l <= tol::LINEAR || l > r0 + r1 + tol::LINEAR || l < (r0 - r1).abs() - tol::LINEAR {
                    return vec![];
                }
                let x = (l * l + r0 * r0 - r1 * r1) / (2.0 * l);
                let h = (r0 * r0 - x * x).max(0.0).sqrt();
                let (ex, ey) = (d.x / l, d.y / l);
                let m = Point2::new(c0.x + ex * x, c0.y + ey * x);
                if h <= tol::LINEAR * 1e-3 {
                    return vec![m];
                }
                vec![
                    Point2::new(m.x - ey * h, m.y + ex * h),
                    Point2::new(m.x + ey * h, m.y - ex * h),
                ]
            }
            _ => vec![],
        }
    }

    /// Whether two curves lie along each other over a stretch (more than a point).
    fn overlaps(&self, o: &Curve) -> bool {
        match (self, o) {
            (Curve::Line { a, b }, Curve::Line { a: p, b: q }) => {
                let u = *b - *a;
                let l = u.length();
                let off = |x: Point2| {
                    let w = x - *a;
                    (u.x * w.y - u.y * w.x).abs() / l.max(1e-300)
                };
                if off(*p) > tol::LINEAR || off(*q) > tol::LINEAR {
                    return false;
                }
                let t = |x: Point2| (x - *a).dot(u) / (l * l).max(1e-300);
                let (s0, s1) = (t(*p).min(t(*q)), t(*p).max(t(*q)));
                (s1.min(1.0) - s0.max(0.0)) * l > tol::LINEAR
            }
            (Curve::Round { c: c0, r: r0, .. }, Curve::Round { c: c1, r: r1, .. }) => {
                if c0.distance(*c1) > tol::LINEAR || (r0 - r1).abs() > tol::LINEAR {
                    return false;
                }
                // a stretch of one inside the other's span: sample the shorter
                let (s, l) = if self.len() <= o.len() {
                    (self, o)
                } else {
                    (o, self)
                };
                let n = 16;
                (1..n).any(|k| {
                    let t = s.len() / r0 * k as f64 / n as f64;
                    l.param(s.point(t)).is_some()
                })
            }
            _ => false,
        }
    }

    /// Its tangent angle and curvature leaving the start of the piece t0..t1 forward, and its
    /// end backward.
    fn leaving(&self, t0: f64, t1: f64) -> ([f64; 2], [f64; 2]) {
        match *self {
            Curve::Line { a, b } => {
                let u = b - a;
                ([angle((u.x, u.y)), angle((-u.x, -u.y))], [0.0, 0.0])
            }
            Curve::Round {
                c, r, start, sweep, ..
            } => {
                let g = sweep.signum();
                let tangent = |t: f64, back: f64| {
                    let p = on_round(c, r, start + g * t);
                    let radial = (p.x - c.x, p.y - c.y);
                    // forward along the turn's sense
                    let f = (-radial.1 * g, radial.0 * g);
                    angle((f.0 * back, f.1 * back))
                };
                ([tangent(t0, 1.0), tangent(t1, -1.0)], [g / r, -g / r])
            }
            Curve::Rigid(ref s) => {
                let pts = s.samples(64);
                let (p0, p1) = (pts[0], pts[1]);
                let (q1, q0) = (pts[pts.len() - 1], s.end());
                (
                    [
                        angle((p1.x - p0.x, p1.y - p0.y)),
                        angle((q1.x - q0.x, q1.y - q0.y)),
                    ],
                    [0.0, 0.0],
                )
            }
        }
    }
}

/// A closed polygon through a loop's samples.
fn polygon(l: &ProfileLoop) -> Vec<Point2> {
    l.segments.iter().flat_map(|(s, _)| s.samples(24)).collect()
}

/// Whether a point lies inside a polygon (by its winding number).
fn inside(poly: &[Point2], q: Point2) -> bool {
    let n = poly.len();
    let mut wind = 0i32;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let cross = (b.x - a.x) * (q.y - a.y) - (q.x - a.x) * (b.y - a.y);
        if a.y <= q.y {
            if b.y > q.y && cross > 0.0 {
                wind += 1;
            }
        } else if b.y <= q.y && cross < 0.0 {
            wind -= 1;
        }
    }
    wind != 0
}

/// The arrangement's closed cycles: each a loop and the component it belongs to.
struct Cycles {
    /// Counter-clockwise: a face's outside.
    faces: Vec<(ProfileLoop, usize)>,
    /// Clockwise: a component's outside, a hole in whatever face holds it.
    rims: Vec<(ProfileLoop, usize)>,
}

fn cycles(sketch: &Sketch, keep: &dyn Fn(EntityId) -> bool) -> Result<Cycles, RegionError> {
    let mut curves: Vec<(Curve, EntityId)> = vec![];
    // closed curves that meet nothing: a loop each, whole
    let mut alone: Vec<(Segment, EntityId)> = vec![];
    for id in sketch.entity_ids() {
        if sketch.is_construction(id) || !keep(id) {
            continue;
        }
        let c = match sketch.entity(id) {
            Some(Entity::Line { a, b }) => Curve::Line {
                a: sketch.point(a),
                b: sketch.point(b),
            },
            Some(Entity::Arc {
                center,
                start,
                end,
                ccw,
            }) => {
                let c = sketch.point(center);
                let (s, e) = (sketch.point(start), sketch.point(end));
                let a0 = dmath::atan2(s.y - c.y, s.x - c.x);
                let a1 = dmath::atan2(e.y - c.y, e.x - c.x);
                let sweep = if ccw {
                    dmath::wrap_tau(a1 - a0)
                } else {
                    -dmath::wrap_tau(a0 - a1)
                };
                Curve::Round {
                    c,
                    r: s.distance(c),
                    start: a0,
                    sweep,
                    whole: false,
                }
            }
            Some(Entity::Circle { center, .. }) => Curve::Round {
                c: sketch.point(center),
                r: sketch.radius(id),
                start: 0.0,
                sweep: dmath::TAU,
                whole: true,
            },
            Some(Entity::Spline { .. } | Entity::Ellipse { .. }) => {
                let Some(s) = sketch.curve(id) else {
                    return Err(RegionError::Degenerate { entity: id });
                };
                Curve::Rigid(Segment::Spline(s))
            }
            _ => continue,
        };
        if !matches!(c, Curve::Rigid(_)) && c.len() <= tol::MIN_LENGTH {
            return Err(RegionError::Degenerate { entity: id });
        }
        curves.push((c, id));
    }
    if curves.is_empty() {
        return Err(RegionError::Empty);
    }
    // where each curve is cut
    let mut cuts: Vec<Vec<f64>> = curves
        .iter()
        .map(|(c, _)| match c {
            Curve::Round { whole: true, .. } => vec![],
            Curve::Round { sweep, .. } => vec![0.0, sweep.abs()],
            _ => vec![0.0, 1.0],
        })
        .collect();
    let n = curves.len();
    for i in 0..n {
        for j in i + 1..n {
            let ((ci, ei), (cj, ej)) = (&curves[i], &curves[j]);
            if let (Curve::Rigid(s), o) | (o, Curve::Rigid(s)) = (ci, cj) {
                let (spline, other) = if matches!(ci, Curve::Rigid(_)) {
                    (*ei, *ej)
                } else {
                    (*ej, *ei)
                };
                if crosses_spline(s, o) {
                    return Err(RegionError::CrossesSpline { spline, other });
                }
                continue;
            }
            if ci.overlaps(cj) {
                return Err(RegionError::Overlap { a: *ei, b: *ej });
            }
            // an end of one landing on the other counts as a meeting
            let mut ps = ci.meets(cj);
            for (x, y) in [(ci, cj), (cj, ci)] {
                if let Curve::Line { a, b } = x {
                    ps.extend([*a, *b].into_iter().filter(|p| y.param(*p).is_some()));
                }
                if let Curve::Round {
                    whole: false, sweep, ..
                } = x
                {
                    let ends = [x.point(0.0), x.point(sweep.abs())];
                    ps.extend(ends.into_iter().filter(|p| y.param(*p).is_some()));
                }
            }
            for p in ps {
                if let (Some(ti), Some(tj)) = (ci.param(p), cj.param(p)) {
                    cuts[i].push(ti);
                    cuts[j].push(tj);
                }
            }
        }
    }
    // the pieces
    let mut points: Vec<Point2> = vec![];
    let mut vertex = |p: Point2| -> usize {
        match points.iter().position(|q| q.distance(p) <= tol::LINEAR) {
            Some(k) => k,
            None => {
                points.push(p);
                points.len() - 1
            }
        }
    };
    let mut pieces: Vec<Piece> = vec![];
    for (k, (c, id)) in curves.iter().enumerate() {
        if let Curve::Rigid(s) = c {
            if s.start().distance(s.end()) <= tol::LINEAR {
                alone.push((s.clone(), *id));
                continue;
            }
            let (leave, bend) = c.leaving(0.0, 1.0);
            pieces.push(Piece {
                seg: s.clone(),
                id: id.0,
                ends: [vertex(s.start()), vertex(s.end())],
                leave,
                bend,
            });
            continue;
        }
        let scale = x_radius(c);
        let mut ts = std::mem::take(&mut cuts[k]);
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() * scale <= tol::LINEAR);
        if let Curve::Round { whole: true, .. } = c {
            match ts.len() {
                0 => {
                    let Curve::Round { c, r, .. } = *c else {
                        unreachable!()
                    };
                    alone.push((
                        Segment::Circle {
                            center: c,
                            radius: r,
                            ccw: true,
                        },
                        *id,
                    ));
                    continue;
                }
                // round from the first cut back to it
                _ => {
                    let first = ts[0];
                    ts.push(first + dmath::TAU);
                }
            }
        }
        for (piece, w) in ts.windows(2).enumerate() {
            let (t0, t1) = (w[0], w[1]);
            if (t1 - t0) * scale <= tol::LINEAR {
                continue;
            }
            let seg = c.piece(t0, t1);
            let (leave, bend) = c.leaving(t0, t1);
            pieces.push(Piece {
                ends: [vertex(seg.start()), vertex(seg.end())],
                seg,
                id: piece_id(*id, piece),
                leave,
                bend,
            });
        }
    }
    // dangling pieces go, till none is left with a free end
    loop {
        let mut degree = vec![0usize; points.len()];
        for p in &pieces {
            degree[p.ends[0]] += 1;
            degree[p.ends[1]] += 1;
        }
        let before = pieces.len();
        pieces.retain(|p| degree[p.ends[0]] > 1 && degree[p.ends[1]] > 1);
        if pieces.len() == before {
            break;
        }
    }
    // half-edges: 2k runs piece k forward, 2k+1 back; each vertex's outgoing ones counter-
    // clockwise by angle, then by how they bend
    let h = pieces.len() * 2;
    let from = |e: usize| pieces[e / 2].ends[e % 2];
    let to = |e: usize| pieces[e / 2].ends[1 - e % 2];
    let mut out: Vec<Vec<usize>> = vec![vec![]; points.len()];
    for e in 0..h {
        out[from(e)].push(e);
    }
    for o in &mut out {
        o.sort_by(|&a, &b| {
            let (pa, pb) = (&pieces[a / 2], &pieces[b / 2]);
            let (aa, ab) = (pa.leave[a % 2], pb.leave[b % 2]);
            if (aa - ab).abs() > 1e-9 {
                aa.total_cmp(&ab)
            } else {
                pa.bend[a % 2].total_cmp(&pb.bend[b % 2])
            }
        });
    }
    // components, for which rim is whose
    let mut comp: Vec<usize> = (0..points.len()).collect();
    fn root(c: &mut [usize], mut x: usize) -> usize {
        while c[x] != x {
            c[x] = c[c[x]];
            x = c[x];
        }
        x
    }
    for p in &pieces {
        let (a, b) = (root(&mut comp, p.ends[0]), root(&mut comp, p.ends[1]));
        comp[a] = b;
    }
    let mut seen = vec![false; h];
    let mut cy = Cycles {
        faces: vec![],
        rims: vec![],
    };
    for start in 0..h {
        if seen[start] {
            continue;
        }
        let mut segs = vec![];
        let mut e = start;
        while !seen[e] {
            seen[e] = true;
            let p = &pieces[e / 2];
            segs.push((
                if e % 2 == 0 {
                    p.seg.clone()
                } else {
                    p.seg.reversed()
                },
                p.id,
            ));
            // on round the vertex it reaches: the next outgoing one clockwise from its twin
            let v = to(e);
            let twin = e ^ 1;
            let at = out[v]
                .iter()
                .position(|&x| x == twin)
                .expect("the twin leaves here");
            e = out[v][(at + out[v].len() - 1) % out[v].len()];
        }
        let l = ProfileLoop { segments: segs };
        let c = root(&mut comp, from(start));
        if l.signed_area() > 0.0 {
            cy.faces.push((l, c));
        } else {
            cy.rims.push((l, c));
        }
    }
    for (k, (s, id)) in alone.into_iter().enumerate() {
        let l = ProfileLoop::new(vec![(s, id.0)]);
        let (fwd, back) = if l.signed_area() > 0.0 {
            (l.clone(), l.reversed())
        } else {
            (l.reversed(), l.clone())
        };
        let c = usize::MAX - k;
        cy.faces.push((fwd, c));
        cy.rims.push((back, c));
    }
    Ok(cy)
}

/// The bit an arrangement's piece carries in its id (with its index in the bits below it, 48..62),
/// apart from the pieces `profile` makes of a kinked curve.
pub const CUT: u64 = 1 << 63;

/// The id of the k-th piece of a cut curve: the curve's own for the first, else marked `CUT`.
pub fn piece_id(e: EntityId, k: usize) -> u64 {
    if k == 0 {
        e.0
    } else {
        e.0 | CUT | ((k as u64) << 48)
    }
}

/// What turns a curve's parameter into a length: a round's radius, a line's length.
fn x_radius(c: &Curve) -> f64 {
    match c {
        Curve::Round { r, .. } => *r,
        Curve::Line { a, b } => a.distance(*b),
        Curve::Rigid(_) => 1.0,
    }
}

/// Whether a spline crosses another curve away from the ends either has (by their samples).
fn crosses_spline(s: &Segment, o: &Curve) -> bool {
    let a: Vec<Point2> = {
        let mut v = s.samples(96);
        v.push(s.end());
        v
    };
    let b: Vec<Point2> = match o {
        Curve::Line { a, b } => vec![*a, *b],
        Curve::Round { sweep, .. } => {
            let n = 96;
            (0..=n)
                .map(|k| o.point(sweep.abs() * k as f64 / n as f64))
                .collect()
        }
        Curve::Rigid(t) => {
            let mut v = t.samples(96);
            v.push(t.end());
            v
        }
    };
    let ends: Vec<Point2> = [a[0], a[a.len() - 1], b[0], b[b.len() - 1]].to_vec();
    let near_end = |p: Point2| ends.iter().any(|e| e.distance(p) <= 1e3 * tol::LINEAR);
    for x in a.windows(2) {
        for y in b.windows(2) {
            let (p, r) = (x[0], x[1] - x[0]);
            let (q, s2) = (y[0], y[1] - y[0]);
            let den = r.x * s2.y - r.y * s2.x;
            if den.abs() < 1e-300 {
                continue;
            }
            let w = q - p;
            let t = (w.x * s2.y - w.y * s2.x) / den;
            let u = (w.x * r.y - w.y * r.x) / den;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) && !near_end(p + r * t) {
                return true;
            }
        }
    }
    false
}

/// The region of the sketch's arrangement a point lies in: the smallest face round it, with
/// the outsides of the other components inside that face as its holes. Only the entities `keep`
/// takes, construction never.
pub fn region_at(
    sketch: &Sketch,
    keep: &dyn Fn(EntityId) -> bool,
    q: Point2,
) -> Result<Profile, RegionError> {
    let cy = cycles(sketch, keep)?;
    let polys: Vec<Vec<Point2>> = cy.faces.iter().map(|f| polygon(&f.0)).collect();
    let smallest_round = |p: Point2, not: Option<usize>| {
        cy.faces
            .iter()
            .enumerate()
            .filter(|(k, f)| Some(f.1) != not && inside(&polys[*k], p))
            .min_by(|a, b| a.1.0.signed_area().total_cmp(&b.1.0.signed_area()))
            .map(|(k, _)| k)
    };
    let Some(face) = smallest_round(q, None) else {
        return Err(RegionError::Outside { at: q });
    };
    let mut loops = vec![cy.faces[face].0.clone()];
    for (rim, c) in &cy.rims {
        if *c == cy.faces[face].1 {
            continue;
        }
        let p = rim.segments[0].0.samples(2)[1];
        if smallest_round(p, Some(*c)) == Some(face) {
            loops.push(rim.clone());
        }
    }
    let p = Profile {
        plane: sketch.plane,
        loops,
    };
    p.normalized_touching().map_err(RegionError::Profile)
}

/// Every face of the arrangement, as a polygon a UI shades and an interior point to name it by.
pub fn faces(
    sketch: &Sketch,
    keep: &dyn Fn(EntityId) -> bool,
) -> Result<Vec<(Vec<Point2>, Point2)>, RegionError> {
    let cy = cycles(sketch, keep)?;
    let mut out = vec![];
    for (l, _) in &cy.faces {
        let poly = polygon(l);
        if let Some(p) = interior(&poly) {
            out.push((poly, p));
        }
    }
    Ok(out)
}

/// A point well inside a polygon: the middle of the widest run of a scanline through its
/// middle height.
fn interior(poly: &[Point2]) -> Option<Point2> {
    let (lo, hi) = poly
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
    let mut best: Option<(f64, Point2)> = None;
    for k in 1..8 {
        let y = lo + (hi - lo) * k as f64 / 8.0;
        let mut xs: Vec<f64> = vec![];
        let n = poly.len();
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if (a.y <= y) != (b.y <= y) {
                xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
            }
        }
        xs.sort_by(f64::total_cmp);
        for w in xs.chunks(2) {
            if let [x0, x1] = w {
                let p = Point2::new((x0 + x1) / 2.0, y);
                if inside(poly, p) && best.is_none_or(|b| x1 - x0 > b.0) {
                    best = Some((x1 - x0, p));
                }
            }
        }
    }
    best.map(|b| b.1)
}

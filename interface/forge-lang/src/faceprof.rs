//! A flat face of the part as a loft's profile: its outer loop on its plane, read from the part
//! as it stands when the loft is reached, so an edit upstream moves it. Lines and arcs (whole
//! circles too) only; the plane's z points out of the part.

use forge_geom::{Curve, Surface, SurfaceGeom as _};
use forge_math::{Frame, Point2, dmath, tol};
use forge_ops::{Profile, ProfileLoop, Segment};
use forge_topo::{Body, FaceId, LoopId, Name};

/// Face `name` of `body` as a profile, or why it can't be one.
pub fn of(body: &Body, name: Name) -> Result<Profile, &'static str> {
    let f = body.face_by_name(name).ok_or("no such face on the part here")?;
    let face = body.face(f);
    let Surface::Plane(p) = &face.surface else {
        return Err("it is not flat");
    };
    let frame = if face.same_sense {
        p.frame
    } else {
        p.frame.flipped()
    };
    let outer = outer(body, f, &frame).ok_or("it has no boundary")?;
    let mut segs = Vec::new();
    for (k, c) in body.lp(outer).coedges().enumerate() {
        let co = body.coedge(c);
        let e = body.edge(co.edge);
        let (a, b) = (body.vertex(e.start).point, body.vertex(e.end).point);
        let (a, b) = if co.forward { (a, b) } else { (b, a) };
        let flat = |q: forge_math::Point3| {
            let l = frame.point_to_local(q);
            Point2::new(l.x, l.y)
        };
        let seg = match &e.curve {
            Curve::Line(_) => Segment::Line {
                a: flat(a),
                b: flat(b),
            },
            Curve::Circle(ci) => {
                let s = ci.frame.z().dot(frame.z().get());
                if (s.abs() - 1.0).abs() > tol::ANGULAR {
                    return Err("an arc of its boundary leans off its plane");
                }
                let s = s.signum();
                let x = frame.vec_to_local(ci.frame.x().get());
                let off = dmath::atan2(x.y, x.x);
                let t = |u: f64| off + s * u;
                let (lo, hi) = (e.range.lo, e.range.hi);
                let (from, to) = if co.forward {
                    (t(lo), t(hi))
                } else {
                    (t(hi), t(lo))
                };
                let centre = flat(ci.frame.origin);
                if hi - lo >= dmath::TAU - tol::ANGULAR {
                    Segment::Circle {
                        center: centre,
                        radius: ci.radius,
                        ccw: to > from,
                    }
                } else {
                    Segment::Arc {
                        center: centre,
                        radius: ci.radius,
                        start: from,
                        sweep: to - from,
                    }
                }
            }
            _ => return Err("its boundary has a curve other than a line or an arc"),
        };
        segs.push((seg, k as u64 + 1));
    }
    Ok(Profile {
        plane: frame,
        loops: vec![ProfileLoop::new(segs)],
    })
}

/// The loop of face `f` enclosing the most area on `frame`.
fn outer(body: &Body, f: FaceId, frame: &Frame) -> Option<LoopId> {
    let area = |l: LoopId| {
        let pts: Vec<Point2> = body
            .lp(l)
            .coedges()
            .flat_map(|c| {
                let co = body.coedge(c);
                let e = body.edge(co.edge);
                (0..8).map(move |i| {
                    let u = i as f64 / 8.0;
                    let t = if co.forward {
                        e.range.lo + e.range.width() * u
                    } else {
                        e.range.hi - e.range.width() * u
                    };
                    let q = frame.point_to_local(forge_geom::CurveGeom::eval(&e.curve, t));
                    Point2::new(q.x, q.y)
                })
            })
            .collect();
        let n = pts.len();
        (0..n)
            .map(|i| {
                let (p, q) = (pts[i], pts[(i + 1) % n]);
                p.x * q.y - q.x * p.y
            })
            .sum::<f64>()
            .abs()
    };
    body.face(f)
        .loops
        .iter()
        .copied()
        .max_by(|&a, &b| area(a).total_cmp(&area(b)))
}

/// Whether every face meeting face `name` along its outer loop leaves it square (its surface's
/// normal at the middle of each edge across the face's own): then a loft leaving the face square
/// to it leaves tangent to them.
pub fn neighbours_square(body: &Body, name: Name) -> bool {
    let Some(f) = body.face_by_name(name) else {
        return false;
    };
    let face = body.face(f);
    let Surface::Plane(p) = &face.surface else {
        return false;
    };
    let z = p.frame.z();
    let Some(outer) = outer(body, f, &p.frame) else {
        return false;
    };
    body.lp(outer).coedges().all(|c| {
        let e = body.edge(body.coedge(c).edge);
        let mid = forge_geom::CurveGeom::eval(&e.curve, e.range.mid());
        e.coedges.iter().all(|&o| {
            let g = body.lp(body.coedge(o).lp).face;
            g == f || {
                let s = &body.face(g).surface;
                s.normal(s.project(mid))
                    .is_some_and(|n| n.dot(z.get()).abs() <= 1e-9)
            }
        })
    })
}

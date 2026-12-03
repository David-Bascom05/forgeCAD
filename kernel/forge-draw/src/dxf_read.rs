//! A DXF file's 2D geometry, read: the ENTITIES section's LINE, CIRCLE, ARC, LWPOLYLINE (bulges as
//! arcs), POLYLINE with its VERTEXes, ELLIPSE and SPLINE, each with its layer, in millimetres
//! (`$INSUNITS` inches, feet, centimetres and metres scaled; unitless taken as millimetres). An
//! entity whose extrusion is -Z (a mirrored one) is read mirrored back into the XY plane. What
//! isn't geometry (text, dimensions, hatches, blocks' inserts) is counted, not read.
//!
//! Read from the published DXF reference's group codes; ASCII DXF only.

use forge_math::{Point2, dmath};

/// One curve of the file, in mm on the XY plane.
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    Point(Point2),
    Line(Point2, Point2),
    Circle(Point2, f64),
    /// Counter-clockwise from `start` to `end`.
    Arc {
        center: Point2,
        start: Point2,
        end: Point2,
    },
    /// `major` is the major axis's end, relative to the centre; `ratio` minor over major; a part of
    /// it from parameter `t0` to `t1` (radians, counter-clockwise), all of it when they span 2π.
    Ellipse {
        center: Point2,
        major: Point2,
        ratio: f64,
        t0: f64,
        t1: f64,
    },
    /// Points it passes through (its fit points, else points on it), closed or not.
    Spline(Vec<Point2>, bool),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dxf {
    /// Each curve with its layer.
    pub curves: Vec<(String, Curve)>,
    /// Entities that aren't curves (TEXT, DIMENSION, INSERT, HATCH, ..), by type, how many.
    pub skipped: Vec<(String, usize)>,
    /// What one drawing unit is in mm.
    pub mm: f64,
}

/// A DXF's text read; `Err` when it isn't an ASCII DXF.
pub fn read(text: &str) -> Result<Dxf, String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if lines.len() < 2 {
        return Err("not a DXF: too short".into());
    }
    let mut pairs: Vec<(i32, &str)> = Vec::with_capacity(lines.len() / 2);
    for k in (0..lines.len() - 1).step_by(2) {
        let code: i32 = lines[k]
            .parse()
            .map_err(|_| format!("not an ASCII DXF: line {} is no group code", k + 1))?;
        pairs.push((code, lines[k + 1]));
    }
    let mut out = Dxf {
        mm: 1.0,
        ..Dxf::default()
    };
    // $INSUNITS: 1 inch, 2 feet, 4 mm, 5 cm, 6 m; 0 unitless
    if let Some(i) = pairs.iter().position(|p| p.0 == 9 && p.1 == "$INSUNITS")
        && let Some(v) = pairs.get(i + 1).filter(|p| p.0 == 70)
    {
        out.mm = match v.1.parse::<i32>().unwrap_or(0) {
            1 => 25.4,
            2 => 304.8,
            5 => 10.0,
            6 => 1000.0,
            _ => 1.0,
        };
    }
    // the ENTITIES section
    let Some(start) = pairs
        .windows(2)
        .position(|w| w[0] == (0, "SECTION") && w[1] == (2, "ENTITIES"))
    else {
        return Ok(out);
    };
    let mut i = start + 2;
    let mut skipped: std::collections::BTreeMap<String, usize> = Default::default();
    let mut poly: Option<Poly> = None;
    while i < pairs.len() {
        if pairs[i] == (0, "ENDSEC") {
            break;
        }
        if pairs[i].0 != 0 {
            i += 1;
            continue;
        }
        let kind = pairs[i].1;
        let mut j = i + 1;
        while j < pairs.len() && pairs[j].0 != 0 {
            j += 1;
        }
        let e = Entity::of(&pairs[i + 1..j]);
        let s = out.mm;
        match kind {
            "LINE" => out.curves.push((e.layer(), Curve::Line(e.p(10, s), e.p(11, s)))),
            "POINT" => out.curves.push((e.layer(), Curve::Point(e.p(10, s)))),
            "CIRCLE" => out
                .curves
                .push((e.layer(), Curve::Circle(e.p(10, s), e.f(40) * s))),
            "ARC" => {
                let (c, r) = (e.p(10, s), e.f(40) * s);
                let (mut a0, mut a1) = (e.f(50).to_radians(), e.f(51).to_radians());
                if e.mirrored() {
                    (a0, a1) = (std::f64::consts::PI - a1, std::f64::consts::PI - a0);
                }
                let at = |a: f64| Point2::new(c.x + r * dmath::cos(a), c.y + r * dmath::sin(a));
                out.curves.push((
                    e.layer(),
                    Curve::Arc {
                        center: c,
                        start: at(a0),
                        end: at(a1),
                    },
                ));
            }
            "ELLIPSE" => {
                let c = e.p(10, s);
                let m = Point2::new(e.f(11) * s * e.sx(), e.f(21) * s);
                let (t0, t1) = (
                    e.get(41).unwrap_or(0.0),
                    e.get(42).unwrap_or(std::f64::consts::TAU),
                );
                out.curves.push((
                    e.layer(),
                    Curve::Ellipse {
                        center: c,
                        major: m,
                        ratio: e.f(40),
                        t0,
                        t1,
                    },
                ));
            }
            "LWPOLYLINE" => {
                let closed = e.int(70) & 1 == 1;
                let verts = e.vertices(s);
                out.curves
                    .extend(polyline(&verts, closed).into_iter().map(|c| (e.layer(), c)));
            }
            "POLYLINE" => {
                poly = Some((e.layer(), vec![], e.int(70) & 1 == 1));
            }
            "VERTEX" => {
                if let Some(p) = &mut poly {
                    p.1.push((e.p(10, s), e.get(42).unwrap_or(0.0)));
                }
            }
            "SEQEND" => {
                if let Some((layer, verts, closed)) = poly.take() {
                    out.curves
                        .extend(polyline(&verts, closed).into_iter().map(|c| (layer.clone(), c)));
                }
            }
            "SPLINE" => {
                let closed = e.int(70) & 1 == 1;
                let fit = e.points(11, 21, s);
                let pts = if fit.len() >= 2 {
                    fit
                } else {
                    let ctrl = e.points(10, 20, s);
                    let knots = e.all(40);
                    let degree = e.int(71).max(1) as usize;
                    sample_bspline(&ctrl, &knots, degree)
                };
                if pts.len() >= 2 {
                    out.curves.push((e.layer(), Curve::Spline(pts, closed)));
                }
            }
            other => *skipped.entry(other.to_string()).or_default() += 1,
        }
        i = j;
    }
    out.skipped = skipped.into_iter().collect();
    Ok(out)
}

/// An old POLYLINE as its VERTEXes come: its layer, the vertices with their bulges, closed.
type Poly = (String, Vec<(Point2, f64)>, bool);

/// One entity's group codes.
struct Entity<'a>(&'a [(i32, &'a str)]);

impl<'a> Entity<'a> {
    fn of(p: &'a [(i32, &'a str)]) -> Entity<'a> {
        Entity(p)
    }
    fn get(&self, code: i32) -> Option<f64> {
        self.0.iter().find(|p| p.0 == code).and_then(|p| p.1.parse().ok())
    }
    fn f(&self, code: i32) -> f64 {
        self.get(code).unwrap_or(0.0)
    }
    fn int(&self, code: i32) -> i64 {
        self.0
            .iter()
            .find(|p| p.0 == code)
            .and_then(|p| p.1.parse().ok())
            .unwrap_or(0)
    }
    fn all(&self, code: i32) -> Vec<f64> {
        self.0
            .iter()
            .filter(|p| p.0 == code)
            .filter_map(|p| p.1.parse().ok())
            .collect()
    }
    fn layer(&self) -> String {
        self.0
            .iter()
            .find(|p| p.0 == 8)
            .map_or_else(|| "0".to_string(), |p| p.1.to_string())
    }
    /// Its extrusion is -Z: drawn from below, so x is mirrored.
    fn mirrored(&self) -> bool {
        self.get(230).is_some_and(|z| z < 0.0)
    }
    fn sx(&self) -> f64 {
        if self.mirrored() { -1.0 } else { 1.0 }
    }
    fn p(&self, x: i32, s: f64) -> Point2 {
        Point2::new(self.f(x) * s * self.sx(), self.f(x + 10) * s)
    }
    /// The points given by codes `cx`/`cy` in order.
    fn points(&self, cx: i32, cy: i32, s: f64) -> Vec<Point2> {
        let xs = self.all(cx);
        let ys = self.all(cy);
        xs.iter()
            .zip(&ys)
            .map(|(x, y)| Point2::new(x * s * self.sx(), y * s))
            .collect()
    }
    /// An LWPOLYLINE's vertices, each with the bulge after it (42), in order.
    fn vertices(&self, s: f64) -> Vec<(Point2, f64)> {
        let mut out: Vec<(Point2, f64)> = Vec::new();
        let mut x = None;
        for &(code, v) in self.0 {
            match code {
                10 => x = v.parse::<f64>().ok(),
                20 => {
                    if let (Some(px), Ok(py)) = (x.take(), v.parse::<f64>()) {
                        out.push((Point2::new(px * s * self.sx(), py * s), 0.0));
                    }
                }
                42 => {
                    if let (Some(last), Ok(b)) = (out.last_mut(), v.parse::<f64>()) {
                        last.1 = if self.mirrored() { -b } else { b };
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// A polyline's segments: a straight one, or an arc where its start vertex has a bulge (the
/// tangent of a quarter of the included angle, positive counter-clockwise).
fn polyline(v: &[(Point2, f64)], closed: bool) -> Vec<Curve> {
    let n = v.len();
    let segs = if closed { n } else { n.saturating_sub(1) };
    let mut out = Vec::new();
    for k in 0..segs {
        let (a, bulge) = v[k];
        let b = v[(k + 1) % n].0;
        if a.distance(b) < 1e-12 {
            continue;
        }
        if bulge.abs() < 1e-12 {
            out.push(Curve::Line(a, b));
            continue;
        }
        let theta = 4.0 * dmath::atan(bulge);
        let chord = a.distance(b);
        let r = chord / (2.0 * dmath::sin(theta / 2.0)).abs();
        let mid = Point2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        // the centre: off the chord's middle, to the left for a counter-clockwise arc
        let d = ((r * r) - (chord / 2.0) * (chord / 2.0)).max(0.0).sqrt();
        let (ux, uy) = ((b.x - a.x) / chord, (b.y - a.y) / chord);
        let left = Point2::new(mid.x - uy * d, mid.y + ux * d);
        let right = Point2::new(mid.x + uy * d, mid.y - ux * d);
        // a minor arc's centre is on the side the arc turns toward; a major arc's the other
        let ccw = bulge > 0.0;
        let major = theta.abs() > std::f64::consts::PI;
        let center = if ccw != major { left } else { right };
        out.push(if ccw {
            Curve::Arc {
                center,
                start: a,
                end: b,
            }
        } else {
            Curve::Arc {
                center,
                start: b,
                end: a,
            }
        });
    }
    out
}

/// Points on a clamped B-spline (control points, knots, degree): 8 a span, ends included.
fn sample_bspline(ctrl: &[Point2], knots: &[f64], p: usize) -> Vec<Point2> {
    let n = ctrl.len();
    if n < 2 || knots.len() != n + p + 1 {
        return ctrl.to_vec();
    }
    let (lo, hi) = (knots[p], knots[n]);
    let spans = n - p;
    let m = 8 * spans.max(1);
    (0..=m)
        .map(|k| {
            let t = lo + (hi - lo) * k as f64 / m as f64;
            de_boor(ctrl, knots, p, t.min(hi - 1e-12 * (hi - lo).max(1.0)).max(lo))
        })
        .chain(std::iter::once(ctrl[n - 1]))
        .collect::<Vec<_>>()
        .windows(2)
        .filter_map(|w| (w[0].distance(w[1]) > 1e-9).then_some(w[0]))
        .chain(std::iter::once(ctrl[n - 1]))
        .collect()
}

fn de_boor(c: &[Point2], u: &[f64], p: usize, t: f64) -> Point2 {
    let n = c.len();
    let mut k = p;
    while k < n - 1 && t >= u[k + 1] {
        k += 1;
    }
    let mut d: Vec<Point2> = (0..=p).map(|j| c[j + k - p]).collect();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = j + k - p;
            let den = u[i + p + 1 - r] - u[i];
            let a = if den.abs() < 1e-15 { 0.0 } else { (t - u[i]) / den };
            d[j] = Point2::new(
                (1.0 - a) * d[j - 1].x + a * d[j].x,
                (1.0 - a) * d[j - 1].y + a * d[j].y,
            );
        }
    }
    d[p]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dxf(entities: &str, units: i32) -> String {
        format!(
            "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n{units}\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
        )
    }

    #[test]
    fn lines_circles_arcs_and_units() {
        let d = read(&dxf(
            "0\nLINE\n8\nCUT\n10\n0\n20\n0\n11\n1\n21\n0\n0\nCIRCLE\n8\n0\n10\n2\n20\n2\n40\n0.5\n0\nARC\n8\n0\n10\n0\n20\n0\n40\n1\n50\n0\n51\n90\n0\nTEXT\n8\n0\n1\nHELLO\n",
            1,
        ))
        .unwrap();
        assert_eq!(d.mm, 25.4);
        assert_eq!(
            d.curves[0],
            (
                "CUT".into(),
                Curve::Line(Point2::new(0.0, 0.0), Point2::new(25.4, 0.0))
            )
        );
        assert_eq!(d.curves[1].1, Curve::Circle(Point2::new(50.8, 50.8), 12.7));
        let Curve::Arc { start, end, .. } = d.curves[2].1 else {
            panic!()
        };
        assert!(start.distance(Point2::new(25.4, 0.0)) < 1e-9 && end.distance(Point2::new(0.0, 25.4)) < 1e-9);
        assert_eq!(d.skipped, [("TEXT".to_string(), 1)]);
    }

    #[test]
    fn a_closed_lwpolyline_with_a_bulge() {
        // a 10 x 10 square whose top edge bulges out into a half circle
        let d = read(&dxf(
            "0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n42\n1\n10\n0\n20\n10\n",
            4,
        ))
        .unwrap();
        assert_eq!(d.curves.len(), 4);
        let Curve::Arc { center, start, end } = d.curves[2].1 else {
            panic!("{:?}", d.curves)
        };
        assert!(center.distance(Point2::new(5.0, 10.0)) < 1e-9, "{center:?}");
        // counter-clockwise from (10,10) over the top to (0,10)
        assert!(
            start.distance(Point2::new(10.0, 10.0)) < 1e-9 && end.distance(Point2::new(0.0, 10.0)) < 1e-9
        );
    }

    #[test]
    fn a_spline_by_its_fit_points_or_its_control_points() {
        let d = read(&dxf(
            "0\nSPLINE\n8\n0\n70\n0\n71\n3\n74\n3\n11\n0\n21\n0\n11\n5\n21\n5\n11\n10\n21\n0\n",
            4,
        ))
        .unwrap();
        assert_eq!(
            d.curves[0].1,
            Curve::Spline(
                vec![
                    Point2::new(0.0, 0.0),
                    Point2::new(5.0, 5.0),
                    Point2::new(10.0, 0.0)
                ],
                false
            )
        );
        // a quadratic Bezier as a B-spline: its middle is the control polygon's quarter-point mix
        let d = read(&dxf(
            "0\nSPLINE\n8\n0\n70\n0\n71\n2\n72\n6\n73\n3\n40\n0\n40\n0\n40\n0\n40\n1\n40\n1\n40\n1\n10\n0\n20\n0\n10\n5\n20\n10\n10\n10\n20\n0\n",
            4,
        ))
        .unwrap();
        let Curve::Spline(pts, false) = &d.curves[0].1 else {
            panic!()
        };
        assert_eq!(pts.first(), Some(&Point2::new(0.0, 0.0)));
        assert!(pts.last().unwrap().distance(Point2::new(10.0, 0.0)) < 1e-9);
        assert!(
            pts.iter().any(|q| q.distance(Point2::new(5.0, 5.0)) < 1e-9),
            "{pts:?}"
        );
    }

    #[test]
    fn not_a_dxf_is_said() {
        assert!(read("hello\nworld\n").is_err());
    }
}

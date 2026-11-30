//! Move an unpinned vertex along an exact straight ruling on a regular surface
//! of revolution. Its fixed angular coordinate preserves each patch's angular span.
use super::super::Study;
use super::{Geometry, Grades, Region, edge, edges};
use forge_bool::classify::Where;
use forge_geom::{Cone, Surface, SurfaceGeom};
use forge_math::{
    Point2, Vec3,
    dmath::{PI, TAU},
    predicates::orient2d,
    tol,
};
use forge_topo::FaceId;
use std::collections::BTreeSet;

struct ChartTriangle {
    uv: [Point2; 3],
    moving: usize,
    sign: f64,
    corner_margin: f64,
}
impl ChartTriangle {
    /// Use the same single-valued angular chart for all trial positions.
    fn new(mut uv: [Point2; 3], moving: usize) -> Option<Self> {
        let theta = uv[moving].x;
        for p in &mut uv {
            let u = p.x - theta;
            p.x = if u > PI {
                u - TAU
            } else if u < -PI {
                u + TAU
            } else {
                u
            };
        }
        let lo = uv.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        let hi = uv.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
        if hi - lo >= PI {
            return None;
        }
        let sign = orient2d(uv[0], uv[1], uv[2]);
        if sign == 0. {
            return None;
        }
        Some(Self {
            uv,
            moving,
            sign,
            corner_margin: 0.,
        })
    }
    fn allows(&self, z: f64) -> bool {
        let mut p = self.uv;
        p[self.moving].y = z;
        let next = orient2d(p[0], p[1], p[2]);
        (next > 0. && self.sign > 0.) || (next < 0. && self.sign < 0.)
    }
}

/// On these analytic surfaces, a constant-u parametric curve is an exact line
/// and v is axial distance. A cone's distance along that line is dv/cos(a).
struct Ruling<'a> {
    axis: Vec3,
    cone: Option<&'a Cone>,
}
impl<'a> Ruling<'a> {
    fn of(s: &'a Surface) -> Option<Self> {
        match s {
            Surface::Cylinder(c) => Some(Self {
                axis: c.frame.z().get(),
                cone: None,
            }),
            Surface::Cone(c) => Some(Self {
                axis: c.frame.z().get(),
                cone: Some(c),
            }),
            _ => None,
        }
    }
    fn allows(&self, chart: &ChartTriangle, v: f64, chord: f64) -> bool {
        if !chart.allows(v) {
            return false;
        }
        let Some(cone) = self.cone else {
            return true;
        };
        let mut uv = chart.uv;
        uv[chart.moving].y = v;
        // A cone radius is affine along v. Positive radii at every corner
        // keep the entire triangle away from the singular/reversed nappe.
        let radii = uv.map(|p| cone.radius_at(p.y));
        if radii.iter().any(|&r| !r.is_finite() || r <= tol::LINEAR) {
            return false;
        }
        // For a convex combination of radial vectors spanning angle w < pi,
        // projection onto their common bisector is >= cos(w/2) times the
        // interpolated radius. This bounds radial (and hence surface) sag
        // everywhere on the linear triangle, including both new oblique edges.
        let lo = uv.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        let hi = uv.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
        let radius = radii.into_iter().fold(0., f64::max);
        let scale = uv.iter().map(|u| u.y.abs().max((u.y * cone.tan_a()).abs())).fold(
            radius.max(cone.radius).max(cone.frame.origin.to_vec().abs_max()),
            f64::max,
        );
        let margin = chart.corner_margin + 128. * f64::EPSILON * scale;
        radii.into_iter().all(|r| r > tol::LINEAR + margin)
            && radius * (hi - lo) * (hi - lo) / 8. + margin < chord
    }
}

impl Region {
    pub(super) fn slide_generators(
        &mut self,
        geo: &Geometry,
        study: &Study,
        local: &BTreeSet<FaceId>,
    ) -> Result<usize, String> {
        let slack = 1. + 16. * f64::EPSILON;
        let h = study.h * slack;
        let mut quality = Grades::new(self, h)?;
        let mut scores = self
            .cells
            .iter()
            .map(|&t| quality.cell(self, geo, t, None))
            .collect::<Vec<_>>();
        if scores.iter().all(|&s| s > 0.) {
            return Ok(0);
        }
        let pinned: BTreeSet<_> = self.trims.keys().flat_map(|&(a, b)| [a, b]).collect();
        let local_edges: BTreeSet<_> = self
            .facets
            .iter()
            .filter(|f| local.contains(&geo.boundary.original_faces[f.face.index()]))
            .flat_map(|f| edges(f.nodes))
            .collect();
        let mut faces = vec![Vec::new(); self.points.len()];
        for (i, p) in self.facets.iter().enumerate() {
            for v in p.nodes {
                faces[v as usize].push(i);
            }
        }
        let mut incident = vec![Vec::new(); self.points.len()];
        for (i, &t) in self.cells.iter().enumerate() {
            for v in t {
                incident[v as usize].push(i);
            }
        }
        let mut budget = 500_000usize;
        for _ in 0..8 {
            let candidates: BTreeSet<_> = self
                .cells
                .iter()
                .zip(&scores)
                .filter(|(_, s)| **s <= 0.)
                .flat_map(|(t, _)| t.iter().copied())
                .collect();
            let mut improved = false;
            for node in candidates {
                if budget == 0 {
                    break;
                }
                let n = node as usize;
                let fs = &faces[n];
                if fs.is_empty() {
                    let star = &incident[n];
                    if star.iter().all(|&i| scores[i] > 0.) {
                        continue;
                    }
                    let old = self.points[n];
                    let neighbours: BTreeSet<_> = star
                        .iter()
                        .flat_map(|&i| self.cells[i])
                        .filter(|&v| v != node)
                        .collect();
                    let mut accepted = None;
                    // No surface point moves. Certify every element in the closed
                    // vertex star before publishing its revised interior coordinate.
                    'directions: for &v in &neighbours {
                        for fraction in [0.125, -0.125, 0.0625, -0.0625, 0.25, -0.25, 0.015625, -0.015625] {
                            let cost = star.len() + 1;
                            if budget < cost {
                                budget = 0;
                                break 'directions;
                            }
                            budget -= cost;
                            let trial = old.lerp(self.points[v as usize], fraction);
                            self.points[n] = trial;
                            for &k in &neighbours {
                                quality.mids.remove(&edge(node, k));
                            }
                            let updated = star
                                .iter()
                                .map(|&i| quality.cell(self, geo, self.cells[i], None))
                                .collect::<Vec<_>>();
                            if updated.iter().all(|&q| q > 0.) && geo.index.classify(trial) == Where::Inside {
                                accepted = Some((trial, updated));
                                break 'directions;
                            }
                        }
                    }
                    self.points[n] = if let Some((p, updated)) = accepted {
                        for (&i, q) in star.iter().zip(updated) {
                            scores[i] = q;
                        }
                        improved = true;
                        p
                    } else {
                        old
                    };
                    for &v in &neighbours {
                        quality.mids.remove(&edge(v, node));
                    }
                    continue;
                }
                if pinned.contains(&node) {
                    continue;
                }
                let f = self.facets[fs[0]].face;
                if fs.iter().any(|&i| self.facets[i].face != f) {
                    continue;
                }
                let surface = &geo.boundary.body.face(f).surface;
                let Some(ruling) = Ruling::of(surface) else {
                    continue;
                };
                let axis = ruling.axis;
                let old = self.points[n];
                let uv = surface.project(old);
                let charts: Option<Vec<_>> = fs
                    .iter()
                    .map(|&i| {
                        let t = self.facets[i].nodes;
                        let points = t.map(|v| self.points[v as usize]);
                        let uv = points.map(|p| surface.project(p));
                        let mut chart = ChartTriangle::new(uv, t.iter().position(|&v| v == node)?)?;
                        if ruling.cone.is_some() {
                            let margin = points
                                .iter()
                                .zip(uv)
                                .map(|(p, u)| {
                                    p.distance(surface.eval(u)) + 128. * f64::EPSILON * p.to_vec().abs_max()
                                })
                                .fold(0., f64::max);
                            chart.corner_margin = margin;
                        }
                        Some(chart)
                    })
                    .collect();
                let Some(charts) = charts else {
                    continue;
                };
                // The same regular chart must also cover the complete starting star.
                if ruling.cone.is_some() && charts.iter().any(|t| !ruling.allows(t, uv.y, geo.chord)) {
                    continue;
                }
                let star = &incident[n];
                let old_scores: Vec<_> = star.iter().map(|&i| scores[i]).collect();
                let mut best = old_scores.iter().filter(|s| **s <= 0.).count();
                if best == 0 {
                    continue;
                }
                let neighbours: BTreeSet<_> = star
                    .iter()
                    .flat_map(|&i| self.cells[i])
                    .filter(|&v| v != node)
                    .collect();
                let mut offsets = Vec::new();
                for &v in &neighbours {
                    let delta = (self.points[v as usize] - old).dot(axis);
                    for scale in [0.125, 0.25, 0.5, 0.75, 1., 1.5, 2., 4.] {
                        offsets.extend([delta * scale, -delta * scale]);
                    }
                }
                offsets.sort_by(f64::total_cmp);
                offsets.dedup();
                offsets.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
                let mut accepted = None;
                for delta in offsets {
                    let cost = star.len() + 1;
                    if budget < cost {
                        budget = 0;
                        break;
                    }
                    budget -= cost;
                    let z = uv.y + delta;
                    let axial_limit = h * ruling.cone.map_or(1., Cone::cos_a);
                    if delta == 0.
                        || delta.abs() > axial_limit
                        || charts.iter().any(|t| !ruling.allows(t, z, geo.chord))
                    {
                        continue;
                    }
                    let p = surface.eval(Point2::new(uv.x, z));
                    if !p.is_finite()
                        || geo.index.point_in_face(f, p) != Where::Inside
                        || neighbours.iter().any(|&v| {
                            local_edges.contains(&edge(v, node))
                                && p.distance(self.points[v as usize]) > study.local_h * slack
                        })
                    {
                        continue;
                    }
                    self.points[n] = p;
                    for &v in &neighbours {
                        quality.mids.remove(&edge(node, v));
                    }
                    let updated: Vec<_> = star
                        .iter()
                        .map(|&i| quality.cell(self, geo, self.cells[i], None))
                        .collect();
                    if updated
                        .iter()
                        .zip(&old_scores)
                        .any(|(q, old)| *q <= 0. && *old > 0.)
                    {
                        continue;
                    }
                    let bad = updated.iter().filter(|x| **x <= 0.).count();
                    if bad < best {
                        best = bad;
                        accepted = Some((p, updated));
                        if bad == 0 {
                            break;
                        }
                    }
                }
                self.points[n] = if let Some((p, updated)) = accepted {
                    for (&i, q) in star.iter().zip(updated) {
                        scores[i] = q;
                    }
                    improved = true;
                    p
                } else {
                    old
                };
                for &v in &neighbours {
                    quality.mids.remove(&edge(node, v));
                }
            }
            if !improved {
                break;
            }
        }
        Ok(scores.iter().filter(|s| **s <= 0.).count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cylinder_chart_refuses_a_fold_across_the_period_seam() {
        let tri = ChartTriangle::new(
            [
                Point2::new(PI - 0.02, 0.),
                Point2::new(-PI + 0.1, 1.),
                Point2::new(PI - 0.12, 1.),
            ],
            0,
        )
        .unwrap();
        assert!(tri.allows(0.3));
        assert!(!tri.allows(1.));
        assert!(!tri.allows(1.2));
    }
    #[test]
    fn conical_ruling_preserves_chart_sag_and_rejects_the_apex() {
        use forge_math::Frame;
        let c = Cone::new(Frame::WORLD, 4., PI / 4.).unwrap();
        let s = Surface::Cone(c);
        let ruling = Ruling::of(&s).unwrap();
        let chart = ChartTriangle::new(
            [Point2::new(0., 2.), Point2::new(-0.12, 1.), Point2::new(0.12, 1.)],
            0,
        )
        .unwrap();
        assert!(ruling.allows(&chart, 2.5, 0.1));
        assert!(!ruling.allows(&chart, 40., 0.01)); // excessive sag at a larger radius
        assert!(!ruling.allows(&chart, 0., 0.1)); // folds across the stationary edge
        let chart = ChartTriangle::new(
            [
                Point2::new(0., -2.),
                Point2::new(-0.12, 0.),
                Point2::new(0.12, 0.),
            ],
            0,
        )
        .unwrap();
        assert!(ruling.allows(&chart, -3., 0.1));
        assert!(!ruling.allows(&chart, c.apex_v() + tol::LINEAR * 0.1, 0.1));
        assert!(!ruling.allows(&chart, c.apex_v() - 1., 0.1));
        assert!(!ruling.allows(&chart, f64::NAN, 0.1));
    }
}

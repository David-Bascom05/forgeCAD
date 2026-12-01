//! Local mesh sizes on a planar sheet, anchored by place: a graded region size around a point
//! and the size along one CAD edge. The mesher spaces the boundary, seeds the interior and
//! refines edges to the smallest size that applies at each place; away from a region the size
//! grows by `GROWTH` mm per mm back to the study's `size_mm`.
use crate::mesh_control::{Control, Kind, Outcome};
use forge_math::{Frame, Point2};
use std::collections::BTreeMap;

/// How fast a region's size grows back to the global size, mm per mm.
pub(crate) const GROWTH: f64 = 0.4;

#[derive(Clone, Debug, Default)]
pub(crate) struct SizeField {
    /// (control index, centre, radius, size), in plane coordinates.
    pub regions: Vec<(usize, Point2, f64, f64)>,
    /// (control index, anchor, size): the CAD edge nearest the anchor takes the size.
    pub edges: Vec<(usize, Point2, f64)>,
}

impl SizeField {
    pub fn new(controls: &[Control], frame: Frame) -> Self {
        let plane = |p| {
            let l = frame.point_to_local(p);
            Point2::new(l.x, l.y)
        };
        let mut field = Self::default();
        for (i, c) in controls.iter().enumerate() {
            match c.kind {
                Kind::Size { radius, size } => field.regions.push((i + 1, plane(c.at), radius, size)),
                Kind::EdgeSize { size } => field.edges.push((i + 1, plane(c.at), size)),
                _ => {}
            }
        }
        field
    }

    pub fn has_regions(&self) -> bool {
        !self.regions.is_empty()
    }

    /// The target edge length at `p`.
    pub fn at(&self, global: f64, p: Point2) -> f64 {
        self.regions.iter().fold(global, |h, &(_, c, r, s)| {
            h.min(s + GROWTH * (p.distance(c) - r).max(0.))
        })
    }

    /// How far from its centre a region still refines.
    fn reach(global: f64, r: f64, s: f64) -> f64 {
        r + (global - s).max(0.) / GROWTH
    }

    /// About how many elements the regions add, for the meshing budget: the integral of 1/h²
    /// over each region's reach (overlaps counted twice, which only errs on the safe side).
    pub fn extra_elements(&self, global: f64) -> f64 {
        self.regions
            .iter()
            .map(|&(_, _, r, s)| {
                let reach = Self::reach(global, r, s);
                let mut sum = std::f64::consts::PI * r * r / (s * s);
                let steps = 64;
                let dr = (reach - r) / steps as f64;
                for k in 0..steps {
                    let rho = r + (k as f64 + 0.5) * dr;
                    let h = s + GROWTH * (rho - r);
                    sum += 2. * std::f64::consts::PI * rho * dr / (h * h);
                }
                2. * sum
            })
            .sum()
    }

    /// Interior seed points: the global lattice where no region reaches, and inside a region's
    /// reach a graded set, each point at least 0.8 h from those before it and 0.5 h from the
    /// boundary, taken finest first so the seam between sizes stays even.
    pub fn seeds(
        &self,
        global: f64,
        boundary: &[Point2],
        lattice: &[Point2],
        bounds: (Point2, Point2),
    ) -> Result<Vec<Point2>, String> {
        let finest = self.regions.iter().fold(global, |h, r| h.min(r.3));
        let mut candidates: Vec<(f64, Point2)> = lattice.iter().map(|&p| (self.at(global, p), p)).collect();
        for &(_, c, r, s) in &self.regions {
            let reach = Self::reach(global, r, s);
            let lo = Point2::new((c.x - reach).max(bounds.0.x), (c.y - reach).max(bounds.0.y));
            let hi = Point2::new((c.x + reach).min(bounds.1.x), (c.y + reach).min(bounds.1.y));
            let dx = 0.4 * s;
            let dy = 0.5 * 3_f64.sqrt() * dx;
            let (nx, ny) = (((hi.x - lo.x) / dx).ceil(), ((hi.y - lo.y) / dy).ceil());
            if !(nx.is_finite() && ny.is_finite())
                || nx.max(0.) * ny.max(0.) + candidates.len() as f64 > 600000.
            {
                return Err("mesh size controls exceed the meshing budget".into());
            }
            for j in 0..ny.max(0.) as usize {
                let shift = if j % 2 == 0 { 0.25 } else { 0.75 };
                for i in 0..nx.max(0.) as usize {
                    let p = Point2::new(lo.x + (i as f64 + shift) * dx, lo.y + (j as f64 + 0.5) * dy);
                    let h = self.at(global, p);
                    if h < global {
                        candidates.push((h, p));
                    }
                }
            }
        }
        candidates.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(a.1.y.total_cmp(&b.1.y))
                .then(a.1.x.total_cmp(&b.1.x))
        });
        let cell = 0.8 * finest;
        let key = |p: Point2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
        let mut grid: BTreeMap<(i64, i64), Vec<(Point2, bool)>> = BTreeMap::new();
        for &p in boundary {
            grid.entry(key(p)).or_default().push((p, true));
        }
        let mut out = Vec::new();
        for (h, p) in candidates {
            let reach = 0.8 * h;
            let span = (reach / cell).ceil() as i64;
            let (kx, ky) = key(p);
            let mut clear = true;
            'search: for gx in kx - span..=kx + span {
                for gy in ky - span..=ky + span {
                    for &(q, rim) in grid.get(&(gx, gy)).map_or(&[][..], Vec::as_slice) {
                        if p.distance(q) < if rim { 0.5 * h } else { reach } {
                            clear = false;
                            break 'search;
                        }
                    }
                }
            }
            if clear {
                grid.entry(key(p)).or_default().push((p, false));
                out.push(p);
            }
        }
        Ok(out)
    }

    /// What each region did on the finished mesh: how many elements lie within its radius.
    pub fn region_outcomes(&self, points: &[Point2], triangles: &[[u32; 3]]) -> Vec<(usize, Outcome)> {
        self.regions
            .iter()
            .map(|&(i, c, r, s)| {
                let (mut n, mut longest) = (0usize, 0_f64);
                for t in triangles {
                    let p = t.map(|v| points[v as usize]);
                    let centroid =
                        Point2::new((p[0].x + p[1].x + p[2].x) / 3., (p[0].y + p[1].y + p[2].y) / 3.);
                    if centroid.distance(c) <= r {
                        n += 1;
                        for k in 0..3 {
                            longest = longest.max(p[k].distance(p[(k + 1) % 3]));
                        }
                    }
                }
                let outcome = if n == 0 {
                    Outcome::NotAttached(format!("no element within {} mm", short(r)))
                } else {
                    Outcome::Applied(format!(
                        "{n} elements within {} mm, longest edge {} mm (target {})",
                        short(r),
                        short(longest),
                        short(s)
                    ))
                };
                (i, outcome)
            })
            .collect()
    }
}

/// An edge-size control's index and the CAD edge it found, or why none.
pub(crate) type Found<E> = (usize, Result<E, String>);

/// Which CAD edge each edge-size anchor names: the nearest within half the global size, refused
/// when two are equally near. `edges` holds each CAD edge's sampled polyline in the plane.
pub(crate) fn resolve_edges<E: Copy + Ord>(
    field: &SizeField,
    global: f64,
    edges: &[(E, Vec<Point2>)],
) -> (BTreeMap<E, f64>, Vec<Found<E>>) {
    let mut sizes = BTreeMap::new();
    let mut found = Vec::new();
    for &(i, at, s) in &field.edges {
        let mut near: Vec<(f64, E)> = edges
            .iter()
            .map(|(e, line)| {
                let d = line
                    .windows(2)
                    .map(|w| segment_distance(at, w[0], w[1]))
                    .fold(f64::INFINITY, f64::min);
                (d, *e)
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let result = match near.as_slice() {
            [] => Err("the sheet has no CAD edges".into()),
            [(d, _), ..] if *d > 0.5 * global => Err(format!(
                "no CAD edge within {} mm (nearest {} mm)",
                short(0.5 * global),
                short(*d)
            )),
            [(d0, _), (d1, _), ..] if *d1 <= d0 + 1e-9 * (1. + d0) => {
                Err("two CAD edges are equally near; move the control onto one".into())
            }
            [(_, e), ..] => {
                let size = sizes.entry(*e).or_insert(s);
                *size = size.min(s);
                Ok(*e)
            }
        };
        found.push((i, result));
    }
    (sizes, found)
}

fn segment_distance(p: Point2, a: Point2, b: Point2) -> f64 {
    let ab = b - a;
    let len = ab.length_sq();
    let t = if len > 0. {
        ((p - a).dot(ab) / len).clamp(0., 1.)
    } else {
        0.
    };
    p.distance(a + ab * t)
}

fn short(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

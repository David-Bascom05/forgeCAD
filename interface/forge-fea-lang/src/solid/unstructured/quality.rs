//! Repair near-coplanar CAD skin tetrahedra and local interior slivers. All new
//! element candidates use the same quadratic CAD edge points as the exported mesh.
mod flips;
mod generators;
use super::{Edge, Geometry, Patch, Region, Tet, edge, edges, halfway};
use forge_bool::classify::Where;
use forge_fea::{EDGES, positive_volume};
use forge_math::{Point3, Vec3, predicates::orient3d};
use forge_topo::FaceId;
use std::collections::{BTreeMap, BTreeSet};

fn faces([a, b, c, d]: Tet) -> [[u32; 3]; 4] {
    [[b, c, d], [a, d, c], [a, b, d], [a, c, b]]
}
fn key(mut f: [u32; 3]) -> [u32; 3] {
    f.sort_unstable();
    f
}

/// Only a strictly convex quadrilateral admits both diagonals in a common
/// projection. A folded-back pair can have arbitrarily small enclosed volume.
fn crossing_diagonals(a: Point3, b: Point3, c: Point3, d: Point3, normal: Vec3) -> bool {
    use forge_math::{Point2, predicates::orient2d};
    let project = |p: Point3| {
        if normal.x.abs() >= normal.y.abs() && normal.x.abs() >= normal.z.abs() {
            Point2::new(p.y, p.z)
        } else if normal.y.abs() >= normal.z.abs() {
            Point2::new(p.z, p.x)
        } else {
            Point2::new(p.x, p.y)
        }
    };
    let [a, b, c, d] = [a, b, c, d].map(project);
    let opposite = |x: f64, y: f64| (x < 0. && y > 0.) || (x > 0. && y < 0.);
    opposite(orient2d(a, b, c), orient2d(a, b, d)) && opposite(orient2d(c, d, a), orient2d(c, d, b))
}

/// Both diagonals must subdivide the same convex patch in a regular, unwrapped
/// (angle, axis-height) chart. Radius is affine in height on a cylinder or a
/// cone, so the maximum corner radius bounds the radial sag everywhere.
fn ruling_diagonal(surface: &forge_geom::Surface, p: [Point3; 4], chord: f64) -> bool {
    use forge_geom::SurfaceGeom;
    use forge_math::dmath::{PI, TAU};
    let mut uv = p.map(|x| surface.project(x));
    let (radius, parameter_scale, minimum_radius) = match surface {
        forge_geom::Surface::Cylinder(c) => (c.radius, c.radius, None),
        forge_geom::Surface::Cone(c) => {
            let radii = uv.map(|u| c.radius_at(u.y));
            if radii
                .iter()
                .any(|&r| !r.is_finite() || r <= forge_math::tol::LINEAR)
            {
                return false;
            }
            let parameter_scale = uv
                .iter()
                .map(|u| u.y.abs().max((u.y * c.tan_a()).abs()))
                .fold(c.radius.max(c.frame.origin.to_vec().abs_max()), f64::max);
            (
                radii.into_iter().fold(0., f64::max),
                parameter_scale,
                Some(radii.into_iter().fold(f64::INFINITY, f64::min)),
            )
        }
        _ => return false,
    };
    let radial_error = uv
        .iter()
        .zip(&p)
        .map(|(&u, &x)| surface.eval(u).distance(x))
        .fold(0., f64::max);
    let theta = uv[0].x;
    for q in &mut uv {
        let d = q.x - theta;
        q.x = if d > PI {
            d - TAU
        } else if d < -PI {
            d + TAU
        } else {
            d
        };
    }
    let span = uv.iter().map(|q| q.x).fold(f64::NEG_INFINITY, f64::max)
        - uv.iter().map(|q| q.x).fold(f64::INFINITY, f64::min);
    let [a, b, c, d] = uv.map(|q| Point3::new(q.x, q.y, 0.));
    let scale = p
        .iter()
        .flat_map(|q| [q.x.abs(), q.y.abs(), q.z.abs()])
        .fold(radius.max(parameter_scale), f64::max);
    let margin = radial_error + 128. * f64::EPSILON * scale;
    span < PI
        && minimum_radius.is_none_or(|r| r > forge_math::tol::LINEAR + margin)
        && radius * span * span / 8. + margin < chord
        && crossing_diagonals(a, b, c, d, Vec3::Z)
}

struct Grades {
    owners: BTreeMap<Edge, FaceId>,
    mids: BTreeMap<Edge, Option<Point3>>,
    max_edge: f64,
}
impl Grades {
    fn new(r: &Region, max_edge: f64) -> Result<Self, String> {
        Ok(Self {
            owners: r.owners()?,
            mids: BTreeMap::new(),
            max_edge,
        })
    }
    /// A trial interior point is the next unused node. Only its incident straight
    /// edges depend on that trial; the shared CAD points in the cache stay valid.
    fn cell(&mut self, r: &Region, g: &Geometry, t: Tet, trial: Option<Point3>) -> f64 {
        let x = t.map(|n| {
            if n as usize == r.points.len() {
                trial.expect("trial vertex supplied")
            } else {
                r.points[n as usize]
            }
        });
        if orient3d(x[0], x[1], x[2], x[3]) <= 0. {
            return -1.;
        }
        let mut q = [Vec3::ZERO; 10];
        q[..4].copy_from_slice(&x.map(|p| p.to_vec()));
        let mut sum_square = 0.;
        for (k, (i, j)) in EDGES.into_iter().enumerate() {
            let length = x[i].distance(x[j]);
            if length > self.max_edge {
                return -1.;
            }
            sum_square += length * length;
            let e = edge(t[i], t[j]);
            let p = if e.1 as usize == r.points.len() {
                halfway(x[i], x[j])
            } else {
                let p = self
                    .mids
                    .entry(e)
                    .or_insert_with(|| g.midpoint(r, e, self.owners.get(&e).copied()).ok());
                let Some(p) = *p else {
                    return -1.;
                };
                p
            };
            q[4 + k] = p.to_vec();
        }
        positive_volume(&q).map_or(-1., |v| {
            let radius = forge_math::dmath::cbrt(3. * v);
            12. * radius * radius / sum_square
        })
    }
}

impl Region {
    pub(super) fn repair_before_size(&mut self, geo: &Geometry) -> Result<(), String> {
        self.remove_skin_slivers(geo, None)?;
        self.seed_sliver_cavities(geo, f64::INFINITY)?;
        Ok(())
    }

    pub(super) fn repair_after_size(
        &mut self,
        geo: &Geometry,
        study: &super::Study,
        local: &BTreeSet<FaceId>,
    ) -> Result<(), String> {
        let max_edge = study.h * (1. + 16. * f64::EPSILON);
        let mut quality = Grades::new(self, max_edge)?;
        let mut cells = std::mem::take(&mut self.cells);
        let mut cache = BTreeMap::new();
        let left = flips::repair(
            &mut cells,
            |t| *cache.entry(t).or_insert_with(|| quality.cell(self, geo, t, None)),
            self.max_cells,
        );
        self.cells = cells;
        if left > 0 {
            self.seed_sliver_cavities(geo, max_edge)?;
            self.remove_skin_slivers(geo, Some((study, local)))?;
            let left = self.slide_generators(geo, study, local)?;
            if left > 0 {
                return Err(format!(
                    "{left} tetrahedra remain uncertified after bounded CAD volume quality repair"
                ));
            }
        }
        Ok(())
    }

    /// A roundoff-thick cell can sit between two diagonals of the same ruled CAD
    /// patch. Exchange the diagonal only on a convex quad with no trim on it.
    /// The two new faces inherit the opposite orientation of the removed cell.
    fn remove_skin_slivers(
        &mut self,
        geo: &Geometry,
        limits: Option<(&super::Study, &BTreeSet<FaceId>)>,
    ) -> Result<(), String> {
        let mut grading = Grades::new(self, f64::INFINITY)?;
        let mut skin: BTreeMap<_, _> = self.facets.iter().map(|p| (key(p.nodes), *p)).collect();
        let mut boundary_edges: BTreeSet<_> = self.facets.iter().flat_map(|p| edges(p.nodes)).collect();
        let mut keep = Vec::with_capacity(self.cells.len());
        for &t in &self.cells {
            let fs = faces(t);
            let ks = fs.map(key);
            let sides: Vec<_> = (0..4).filter(|&i| skin.contains_key(&ks[i])).collect();
            let candidate = (|| {
                let [i, j] = *sides.as_slice() else {
                    return None;
                };
                let face = skin[&ks[i]].face;
                if face != skin[&ks[j]].face {
                    return None;
                }
                let mut shared = fs[i].into_iter().filter(|v| fs[j].contains(v));
                let old = edge(shared.next()?, shared.next()?);
                let new = edge(t[i], t[j]);
                if self.trims.contains_key(&old) || boundary_edges.contains(&new) {
                    return None;
                }
                let [a, b, c] = fs[i].map(|v| self.points[v as usize]);
                let normal = (b - a).cross(c - a);
                if !crossing_diagonals(
                    self.points[old.0 as usize],
                    self.points[old.1 as usize],
                    self.points[new.0 as usize],
                    self.points[new.1 as usize],
                    normal,
                ) {
                    return None;
                }
                let height = (self.points[t[i] as usize] - a).dot(normal).abs() / normal.length();
                let span = EDGES
                    .into_iter()
                    .map(|(a, b)| self.points[t[a] as usize].distance(self.points[t[b] as usize]))
                    .fold(0., f64::max);
                if !height.is_finite() {
                    return None;
                }
                if let Some((study, local)) = limits {
                    let target = if local.contains(&geo.boundary.original_faces[face.index()]) {
                        study.local_h
                    } else {
                        study.h
                    };
                    if self.points[new.0 as usize].distance(self.points[new.1 as usize])
                        > target * (1. + 16. * f64::EPSILON)
                    {
                        return None;
                    }
                }
                if height > 128. * f64::EPSILON * span {
                    if limits.is_none() || grading.cell(self, geo, t, None) > 0. {
                        return None;
                    }
                    let surface = &geo.boundary.body.face(face).surface;
                    let quad = [old.0, old.1, new.0, new.1].map(|n| self.points[n as usize]);
                    if !ruling_diagonal(surface, quad, geo.chord) {
                        return None;
                    }
                }
                geo.midpoint(self, new, Some(face)).ok()?;
                let mut replacements = Vec::new();
                for (k, &[a, b, c]) in fs.iter().enumerate() {
                    if k != i && k != j {
                        let ns = [a, c, b];
                        let [x, y, z] = ns.map(|v| self.points[v as usize]);
                        if (y - x).cross(z - x).dot(normal) <= 0. {
                            return None;
                        }
                        replacements.push(Patch { nodes: ns, face });
                    }
                }
                Some((old, new, i, j, replacements))
            })();
            if let Some((old, new, i, j, patches)) = candidate {
                skin.remove(&ks[i]);
                skin.remove(&ks[j]);
                for p in patches {
                    skin.insert(key(p.nodes), p);
                }
                boundary_edges.remove(&old);
                boundary_edges.insert(new);
            } else {
                keep.push(t);
            }
        }
        if keep.len() != self.cells.len() {
            self.cells = keep;
            self.facets = skin.into_values().collect();
        }
        Ok(())
    }

    /// Cone a small connected cavity to one actual material-interior point. Every
    /// boundary triangle is reused in its outward orientation. Positivity of all
    /// cones establishes visibility; any non-star-shaped trial is discarded.
    fn seed_sliver_cavities(&mut self, geo: &Geometry, max_edge: f64) -> Result<(), String> {
        let mut quality = Grades::new(self, max_edge)?;
        let mut tests = 0usize;
        for _ in 0..40 {
            let bad: Vec<_> = self
                .cells
                .iter()
                .enumerate()
                .filter(|&(_, &t)| quality.cell(self, geo, t, None) <= 0.)
                .map(|(i, _)| i)
                .collect();
            if bad.is_empty() {
                break;
            }
            let mut neighbours = BTreeMap::<[u32; 3], Vec<usize>>::new();
            for (i, &t) in self.cells.iter().enumerate() {
                for f in faces(t) {
                    neighbours.entry(key(f)).or_default().push(i);
                }
            }
            let mut chosen = None;
            'seeds: for seed in bad {
                let centroid = |t: Tet| {
                    let [a, b, c, d] = t.map(|n| self.points[n as usize]);
                    a + ((b - a) + (c - a) + (d - a)) * 0.25
                };
                let near = centroid(self.cells[seed]);
                let mut group = BTreeSet::from([seed]);
                let mut frontier = vec![seed];
                for _ in 0..4 {
                    let mut next = Vec::new();
                    for i in frontier {
                        for f in faces(self.cells[i]) {
                            for &n in &neighbours[&key(f)] {
                                if group.insert(n) {
                                    next.push(n);
                                }
                            }
                        }
                    }
                    frontier = next;
                    if group.len() > 90 {
                        break;
                    }
                    let mut wall = BTreeMap::new();
                    let mut vertices = BTreeSet::new();
                    for &i in &group {
                        let t = self.cells[i];
                        vertices.extend(t);
                        for f in faces(t) {
                            let k = key(f);
                            if wall.insert(k, f).is_some() {
                                wall.remove(&k);
                            }
                        }
                    }
                    if vertices != wall.values().flatten().copied().collect() {
                        continue;
                    }
                    let id = self.points.len() as u32;
                    let out: Vec<_> = wall.values().map(|&[a, b, c]| [id, a, b, c]).collect();
                    if self.cells.len() - group.len() + out.len() > self.max_cells {
                        continue;
                    }
                    let center = near
                        + group
                            .iter()
                            .map(|&i| centroid(self.cells[i]) - near)
                            .fold(Vec3::ZERO, |s, v| s + v)
                            / group.len() as f64;
                    let mut choices = vec![center, near];
                    for &i in &group {
                        let c = centroid(self.cells[i]);
                        for fraction in [0.1, 0.25, 0.5, 0.75] {
                            choices.push(near.lerp(c, fraction));
                        }
                    }
                    for p in choices {
                        if tests + out.len() > 500_000 {
                            return Ok(());
                        }
                        let valid = out.iter().all(|&t| {
                            tests += 1;
                            quality.cell(self, geo, t, Some(p)) > 0.
                        });
                        if valid && geo.index.classify(p) == Where::Inside {
                            chosen = Some((p, group, out));
                            break 'seeds;
                        }
                    }
                }
            }
            let Some((p, ids, out)) = chosen else {
                break;
            };
            let mut i = 0;
            self.cells.retain(|_| {
                i += 1;
                !ids.contains(&(i - 1))
            });
            self.cells.extend(out);
            self.points.push(p);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cylinder_exchange_respects_the_angular_chord_budget() {
        use forge_geom::{Cylinder, SurfaceGeom};
        let cylinder = Cylinder {
            frame: forge_math::Frame::WORLD,
            radius: 2.,
        };
        let quad = [(0., 0.), (0.4, 1.), (0., 1.), (0.4, 0.)]
            .map(|(u, v)| cylinder.eval(forge_math::Point2::new(u, v)));
        assert!(ruling_diagonal(
            &forge_geom::Surface::Cylinder(cylinder),
            quad,
            0.05
        ));
        assert!(!ruling_diagonal(
            &forge_geom::Surface::Cylinder(cylinder),
            quad,
            0.03
        ));
        let folded = [
            quad[0],
            quad[1],
            quad[2],
            cylinder.eval(forge_math::Point2::new(0.05, 0.5)),
        ];
        assert!(!ruling_diagonal(
            &forge_geom::Surface::Cylinder(cylinder),
            folded,
            0.05
        ));
    }

    #[test]
    fn roundoff_thick_fold_back_cannot_exchange_its_diagonal() {
        let [a, b, c, d] = [(0., 0.), (1., 0.), (0.5, 1.), (0.5, 0.3)].map(|(x, y)| Point3::new(x, y, 0.));
        assert!(!crossing_diagonals(a, b, c, d + Vec3::Z * 1e-15, Vec3::Z));
        assert!(crossing_diagonals(
            a,
            b,
            c,
            Point3::new(0.5, -0.3, 1e-15),
            Vec3::Z
        ));
    }
    #[test]
    fn cone_diagonal_requires_regular_coverage_and_represented_chord_bound() {
        use forge_geom::{Cone, Surface, SurfaceGeom};
        use forge_math::{Frame, Point2, dmath::PI};
        let cone = Cone::new(Frame::WORLD, 8., PI * 0.25).unwrap();
        let s = Surface::Cone(cone);
        let quad = [(0., 0.), (0., 4.), (-0.15, 2.), (0.11, 2.)].map(|(u, v)| s.eval(Point2::new(u, v)));
        assert!(ruling_diagonal(&s, quad, 0.105));
        assert!(!ruling_diagonal(&s, quad, 0.09));
        let mut distant = Frame::WORLD;
        distant.origin = Point3::new(0., 0., 1e12);
        let far = Cone::new(distant, 8. + 1e12 * cone.tan_a(), PI * 0.25).unwrap();
        let other = Surface::Cone(far);
        // The same small world-space patch on a remote reference section has
        // cancellation in r0+v*tan(a) and in the axial translation.
        assert!(!ruling_diagonal(&other, quad, 0.105));
        assert!(ruling_diagonal(&other, quad, 0.2));
        let mut off = quad;
        off[0].x += 0.02;
        assert!(!ruling_diagonal(&s, off, 0.105));
        let mut singular = quad;
        singular[0] = cone.apex();
        assert!(!ruling_diagonal(&s, singular, 1.));
        let folded = [quad[0], quad[2], quad[1], quad[3]];
        assert!(!ruling_diagonal(&s, folded, 0.105));
    }
}

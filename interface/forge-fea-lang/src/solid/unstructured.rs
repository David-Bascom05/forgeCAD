//! Lift a certified, face-labelled volume fill into a conforming CAD-bound Tet10 mesh.
mod hierarchy;
mod quality;
mod refinement;
use super::{
    Study,
    boundary::{self, Boundary},
};
use forge_bool::classify::{Index, Where};
use forge_fea::{EDGES, Mesh};
use forge_geom::{CurveGeom, Surface, SurfaceGeom};
use forge_math::{Point3, predicates::orient3d, tol};
use forge_topo::{Body, EdgeId, FaceId};
use std::collections::{BTreeMap, BTreeSet};

// Up to 300,000 Tet10, about 1.3 million unknowns: past 60,000 free unknowns an untied model
// solves by p-multigrid conjugate gradients (forge_fea::pmg), with no whole-matrix factor.
const MAX_CELLS: usize = 300_000;
// Applied only after a valid coarser CAD mesh has been constructed and inspected.
const MAX_NESTED_CELLS: usize = 600_000;
type Edge = (u32, u32);
type Tet = [u32; 4];
fn edge(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}
fn edges([a, b, c]: [u32; 3]) -> [Edge; 3] {
    [edge(a, b), edge(b, c), edge(c, a)]
}
fn halfway(a: Point3, b: Point3) -> Point3 {
    Point3::new(a.x.midpoint(b.x), a.y.midpoint(b.y), a.z.midpoint(b.z))
}

#[derive(Clone, Copy)]
struct Patch {
    nodes: [u32; 3],
    face: FaceId,
}
#[derive(Clone, Copy)]
struct Trim {
    id: EdgeId,
    first: f64,
    last: f64,
}
impl Trim {
    fn parameter(self, t: f64) -> f64 {
        if t == 0.5 {
            self.first.midpoint(self.last)
        } else {
            self.first + (self.last - self.first) * t
        }
    }

    fn new(id: EdgeId, a: u32, b: u32, ta: f64, tb: f64) -> Self {
        let (first, last) = if a < b { (ta, tb) } else { (tb, ta) };
        Self { id, first, last }
    }
}
struct Region {
    max_cells: usize,
    points: Vec<Point3>,
    cells: Vec<Tet>,
    facets: Vec<Patch>,
    trims: BTreeMap<Edge, Trim>,
}
struct Geometry<'a> {
    boundary: &'a Boundary,
    index: Index<'a>,
    chord: f64,
}
impl Geometry<'_> {
    fn point_on_face(&self, id: FaceId, chord: Point3) -> Result<Point3, String> {
        let surface = &self.boundary.body.face(id).surface;
        let p = if let Surface::Plane(plane) = surface {
            chord + plane.normal_vec().get() * (-plane.signed_distance(chord))
        } else {
            surface.eval(surface.project(chord))
        };
        if !p.is_finite()
            || p.distance(chord) > self.chord + tol::LINEAR
            || self.index.point_in_face(id, p) == Where::Outside
        {
            return Err(format!(
                "CAD projection leaves trimmed face {} or exceeds its chord tolerance",
                id.index()
            ));
        }
        Ok(p)
    }
    fn midpoint(&self, r: &Region, e: Edge, owner: Option<FaceId>) -> Result<Point3, String> {
        self.edge_point(r, e, owner, 0.5)
    }
    fn edge_point(
        &self,
        r: &Region,
        e: Edge,
        owner: Option<FaceId>,
        fraction: f64,
    ) -> Result<Point3, String> {
        let a = r.points[e.0 as usize];
        let b = r.points[e.1 as usize];
        let m = if fraction == 0.5 {
            halfway(a, b)
        } else {
            a.lerp(b, fraction)
        };
        let exact = if let Some(trim) = r.trims.get(&e) {
            let curve = &self.boundary.body.edge(trim.id).curve;
            curve.eval(trim.parameter(fraction))
        } else if let Some(id) = owner {
            self.point_on_face(id, m)?
        } else {
            m
        };
        if !exact.is_finite() || exact == a || exact == b || exact.distance(m) > self.chord + tol::LINEAR {
            return Err(format!(
                "cannot certify midpoint of mesh edge {e:?} against the CAD boundary"
            ));
        }
        Ok(exact)
    }
}
impl Region {
    /// Recoveries insert vertices in a linear PLC. Reconstruct each constrained
    /// point in ancestry order before using it in a quadratic solid element.
    fn recover(
        &mut self,
        geo: &Geometry,
        source_faces: &[FaceId],
        added: &[forge_fea::BoundaryVertex],
    ) -> Result<(), String> {
        for v in added {
            let p = self.place(geo, source_faces, v)?;
            self.points[v.node as usize] = p;
        }
        Ok(())
    }

    /// Where recovery vertex `v` belongs on the CAD (its ancestors already placed), splitting
    /// the trim it lies on.
    fn place(
        &mut self,
        geo: &Geometry,
        source_faces: &[FaceId],
        v: &forge_fea::BoundaryVertex,
    ) -> Result<Point3, String> {
        use forge_fea::BoundarySource;
        {
            let n = v.node;
            let p = match v.source {
                BoundarySource::Edge {
                    edge: [a, b],
                    fraction,
                    parents,
                } => {
                    if a >= n || b >= n || !(fraction > 0. && fraction < 1.) {
                        return Err("invalid recovered CAD edge ancestry".into());
                    }
                    let e = edge(a, b);
                    let [f, g] = parents.map(|i| source_faces[i]);
                    if f != g && !self.trims.contains_key(&e) {
                        return Err("recovered CAD patch intersection has no curve identity".into());
                    }
                    let t = if a == e.0 { fraction } else { 1. - fraction };
                    let p = geo.edge_point(self, e, Some(f), t)?;
                    self.split_trim(e, n, t);
                    p
                }
                BoundarySource::Facet {
                    facet,
                    weights,
                    parent,
                } => {
                    if facet.iter().any(|&i| i >= n)
                        || weights.iter().any(|&x| !x.is_finite() || x <= 0.)
                        || (weights.iter().sum::<f64>() - 1.).abs() > 16. * f64::EPSILON
                    {
                        return Err("invalid recovered CAD facet ancestry".into());
                    }
                    let f = source_faces[parent];
                    let s = &geo.boundary.body.face(f).surface;
                    let [a, b, c] = facet.map(|i| self.points[i as usize]);
                    let chord = a + (b - a) * weights[1] + (c - a) * weights[2];
                    // A cylinder has a unique nearest point away from its axis. Restrict
                    // the three parent corners to its local hemisphere about the new point.
                    match s {
                        Surface::Plane(_) => (),
                        Surface::Cylinder(cylinder) => {
                            let normal_at = |p: Point3| {
                                let v = p - cylinder.frame.origin;
                                let axis = cylinder.frame.z().get();
                                v - axis * v.dot(axis)
                            };
                            let radial = normal_at(chord);
                            if [a, b, c].iter().any(|&p| normal_at(p).dot(radial) <= 0.) {
                                return Err("ambiguous cylindrical recovery facet".into());
                            }
                        }
                        _ => {
                            return Err(format!(
                                "cannot certify interior facet recovery on a {} CAD face",
                                s.kind()
                            ));
                        }
                    }
                    geo.point_on_face(f, chord)?
                }
            };
            Ok(p)
        }
    }
    fn inverted(&self) -> Option<usize> {
        self.cells.iter().position(|t| {
            let [a, b, c, d] = t.map(|v| self.points[v as usize]);
            orient3d(a, b, c, d) <= 0.
        })
    }
    /// Fill the CAD boundary with every recovery vertex placed on the CAD as it is inserted.
    fn fill_placed(&mut self, geo: &Geometry, boundary: &Boundary) -> Result<(), String> {
        let labels = boundary
            .face_of
            .iter()
            .map(|f| f.index() as u32)
            .collect::<Vec<_>>();
        let points: Vec<_> = boundary.nodes.iter().map(|p| p.to_vec()).collect();
        // a scratch region mirrors the fill's points and splits its trims as vertices arrive
        let mut scratch = Region {
            max_cells: self.max_cells,
            points: Vec::new(),
            cells: Vec::new(),
            facets: Vec::new(),
            trims: self.trims.clone(),
        };
        let mut place = |v: &forge_fea::BoundaryVertex, now: &[forge_math::Vec3]| {
            scratch.points = now.iter().map(|p| Point3::new(p.x, p.y, p.z)).collect();
            scratch.place(geo, &boundary.face_of, v).ok().map(|p| p.to_vec())
        };
        let fill = forge_fea::fill_cad_boundary_placed(
            &points,
            &boundary.triangles,
            &labels,
            tol::LINEAR,
            &mut place,
        )?;
        self.facets = fill
            .boundary
            .into_iter()
            .map(|p| Patch {
                nodes: p.nodes,
                face: boundary.face_of[p.parent],
            })
            .collect();
        self.points = fill
            .points
            .into_iter()
            .map(|p| Point3::new(p.x, p.y, p.z))
            .collect();
        self.cells = fill.cells;
        self.recover(geo, &boundary.face_of, &fill.added_boundary_vertices)?;
        let faces: Vec<_> = self.facets.iter().map(|p| p.nodes).collect();
        boundary::check_embedding(&self.points, &faces)?;
        if let Some(i) = self.inverted() {
            return Err(format!(
                "inverted tetrahedron {} at nodes {:?}",
                i + 1,
                self.cells[i]
            ));
        }
        Ok(())
    }

    // Projecting a recovered trim vertex onto its true CAD curve can invalidate
    // the original linear cavity. Rebuild against the relocated boundary itself.
    fn refill_projected(&mut self, geo: &Geometry) -> Result<(), String> {
        let nodes: Vec<_> = self.points.iter().map(|p| p.to_vec()).collect();
        let faces: Vec<_> = self.facets.iter().map(|p| p.nodes).collect();
        let source: Vec<_> = self.facets.iter().map(|p| p.face).collect();
        let labels = source.iter().map(|f| f.0).collect::<Vec<_>>();
        boundary::check_embedding(&self.points, &faces)?;
        let fill = forge_fea::fill_cad_boundary(&nodes, &faces, &labels, tol::LINEAR)?;
        self.facets = fill
            .boundary
            .into_iter()
            .map(|p| Patch {
                nodes: p.nodes,
                face: source[p.parent],
            })
            .collect();
        self.points = fill
            .points
            .into_iter()
            .map(|p| Point3::new(p.x, p.y, p.z))
            .collect();
        self.cells = fill.cells;
        self.recover(geo, &source, &fill.added_boundary_vertices)?;
        if let Some(i) = self.inverted() {
            return Err(format!(
                "CAD projection after boundary recovery inverted tetrahedron {} at nodes {:?}",
                i + 1,
                self.cells[i]
            ));
        }
        Ok(())
    }

    fn split_trim(&mut self, e: Edge, node: u32, fraction: f64) {
        if let Some(trim) = self.trims.remove(&e) {
            let t = trim.parameter(fraction);
            self.trims
                .insert(edge(e.0, node), Trim::new(trim.id, e.0, node, trim.first, t));
            self.trims
                .insert(edge(node, e.1), Trim::new(trim.id, node, e.1, t, trim.last));
        }
    }
    fn owners(&self) -> Result<BTreeMap<Edge, FaceId>, String> {
        let mut owners = BTreeMap::new();
        for p in &self.facets {
            for e in edges(p.nodes) {
                if owners.insert(e, p.face).is_some_and(|id| id != p.face) && !self.trims.contains_key(&e) {
                    return Err(format!("two CAD patches meet on an unconstrained edge {e:?}"));
                }
            }
        }
        if self.trims.keys().any(|e| !owners.contains_key(e)) {
            return Err("volume fill lost a constrained CAD edge".into());
        }
        Ok(owners)
    }
    /// Bisect disjoint tetrahedron stars in batches. Adjacent faces on either side
    /// of an edge always receive the same new vertex, regardless of their targets.
    fn size(&mut self, geo: &Geometry, study: &Study, local: &Sizes) -> Result<(), String> {
        loop {
            if self.cells.len() > self.max_cells {
                return Err("requested solid mesh exceeds the 300000 tetrahedron solve budget".into());
            }
            let owners = self.owners()?;
            let local_edges = local.edges(&self.facets, geo);
            let mut stars = BTreeMap::<Edge, Vec<usize>>::new();
            for (i, t) in self.cells.iter().enumerate() {
                for (a, b) in EDGES {
                    stars.entry(edge(t[a], t[b])).or_default().push(i);
                }
            }
            let mut overdue = Vec::new();
            for (&e, star) in &stars {
                let (a, b) = (self.points[e.0 as usize], self.points[e.1 as usize]);
                let target = local.target(local_edges.get(&e).copied(), a, b, study.h);
                let length = a.distance(b);
                if !length.is_finite() {
                    return Err("nonfinite mesh edge length".into());
                }
                if length > target * (1. + 16. * f64::EPSILON) {
                    overdue.push((length / target, e, star));
                }
            }
            if overdue.is_empty() {
                return Ok(());
            }
            overdue.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut used = vec![false; self.cells.len()];
            let mut split = BTreeMap::new();
            let mut blocked = None;
            for (_, e, star) in overdue {
                if star.iter().any(|&i| used[i]) {
                    continue;
                }
                if self.cells.len() + star.len() > self.max_cells {
                    return Err("requested solid mesh exceeds the 300000 tetrahedron solve budget".into());
                }
                let p = geo.midpoint(self, e, owners.get(&e).copied())?;
                let m = self.points.len() as u32;
                let children = |i: usize| {
                    let t = self.cells[i];
                    [
                        t.map(|n| if n == e.1 { m } else { n }),
                        t.map(|n| if n == e.0 { m } else { n }),
                    ]
                };
                let mut change = Vec::with_capacity(star.len());
                for &i in star {
                    let [left, right] = children(i);
                    if [left, right].iter().any(|t| {
                        let [a, b, c, d] = t.map(|n| if n == m { p } else { self.points[n as usize] });
                        orient3d(a, b, c, d) <= 0.
                    }) {
                        blocked = Some((e, i));
                        break;
                    }
                    change.push((i, left, right));
                }
                if change.len() != star.len() {
                    continue;
                }
                self.points.push(p);
                split.insert(e, m);
                for (i, left, right) in change {
                    used[i] = true;
                    self.cells[i] = left;
                    self.cells.push(right);
                }
                self.split_trim(e, m, 0.5);
            }
            if split.is_empty() {
                let (e, i) = blocked.expect("a nonempty star was eligible");
                return Err(format!(
                    "CAD refinement of edge {e:?} would invert tetrahedron {} at nodes {:?}",
                    i + 1,
                    self.cells[i]
                ));
            }
            for i in 0..self.facets.len() {
                let patch = self.facets[i];
                let n = patch.nodes;
                for j in 0..3 {
                    let (u, v, w) = (n[j], n[(j + 1) % 3], n[(j + 2) % 3]);
                    if let Some(&m) = split.get(&edge(u, v)) {
                        self.facets[i].nodes = [u, m, w];
                        self.facets.push(Patch {
                            nodes: [m, v, w],
                            ..patch
                        });
                        break;
                    }
                }
            }
        }
    }
    fn quadratic(&self, geo: &Geometry, selectors: &[BTreeSet<FaceId>]) -> Result<Mesh, String> {
        let owners = self.owners()?;
        let mut points = self.points.iter().map(|p| p.to_vec()).collect::<Vec<_>>();
        let mut mids = BTreeMap::new();
        let mut cells = Vec::with_capacity(self.cells.len());
        for tet in &self.cells {
            let mut q = [0; 10];
            q[..4].copy_from_slice(&tet.map(|n| n as usize));
            for (i, (a, b)) in EDGES.into_iter().enumerate() {
                let e = edge(tet[a], tet[b]);
                let id = match mids.entry(e) {
                    std::collections::btree_map::Entry::Occupied(o) => *o.get(),
                    std::collections::btree_map::Entry::Vacant(v) => {
                        let p = geo.midpoint(self, e, owners.get(&e).copied())?;
                        let id = points.len();
                        points.push(p.to_vec());
                        v.insert(id);
                        id
                    }
                };
                q[4 + i] = id;
            }
            cells.push(q);
        }
        let mut fixed = BTreeSet::new();
        let mut loaded = Vec::new();
        for p in &self.facets {
            let source = geo.boundary.original_faces[p.face.index()];
            let is_fixed = selectors[0].contains(&source);
            let is_loaded = selectors[1].contains(&source);
            if !(is_fixed || is_loaded) {
                continue;
            }
            let [a, b, c] = p.nodes.map(|n| n as usize);
            let [ab, bc, ca] = edges(p.nodes).map(|e| mids[&e]);
            let tri = [a, b, c, ab, bc, ca];
            if is_fixed {
                fixed.extend(tri);
            }
            if is_loaded {
                loaded.push(tri);
            }
        }
        Ok(Mesh {
            points,
            cells,
            fixed: fixed.into_iter().collect(),
            loaded,
        })
    }
}

/// Each sized CAD face's target edge length, mm: the refine face's `local_mm` and any anchored
/// face sizes, the smallest where both name a face. With `grade`, also a field over the volume:
/// an edge's target is the smallest face size plus GRADE times its midpoint's distance from that
/// face, never past the study size, so cells grow away from a finely sized face instead of
/// jumping to the study size.
#[derive(Clone, Debug, Default)]
pub(super) struct Sizes {
    pub faces: BTreeMap<FaceId, f64>,
    pub grade: bool,
    sites: Option<Sites>,
}

/// Growth of the graded field, size per distance (mm/mm).
const GRADE: f64 = 0.4;

/// The boundary nodes of sized faces with their sizes, in a static k-d tree: each node keeps its
/// subtree's bounding box and smallest size, so a query skips any subtree that cannot beat the
/// best graded size found so far.
#[derive(Clone, Debug)]
struct Sites {
    /// Sites in tree order: a subtree is a contiguous range, split at its middle element.
    sites: Vec<(Point3, f64)>,
    /// Per subtree (by its range's middle index): bounding box and smallest size.
    boxes: Vec<(Point3, Point3, f64)>,
}
impl Sites {
    fn new(mut sites: Vec<(Point3, f64)>) -> Self {
        fn build(s: &mut [(Point3, f64)], boxes: &mut [(Point3, Point3, f64)], offset: usize, depth: usize) {
            if s.is_empty() {
                return;
            }
            let axis = depth % 3;
            let coord = |p: &Point3| [p.x, p.y, p.z][axis];
            s.sort_unstable_by(|a, b| coord(&a.0).total_cmp(&coord(&b.0)).then(a.1.total_cmp(&b.1)));
            let mid = s.len() / 2;
            let mut lo = s[0].0;
            let mut hi = s[0].0;
            let mut small = f64::INFINITY;
            for &(p, size) in s.iter() {
                lo = Point3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
                hi = Point3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
                small = small.min(size);
            }
            boxes[offset + mid] = (lo, hi, small);
            let (left, right) = s.split_at_mut(mid);
            build(left, boxes, offset, depth + 1);
            build(&mut right[1..], boxes, offset + mid + 1, depth + 1);
        }
        let mut boxes = vec![(Point3::ORIGIN, Point3::ORIGIN, 0.); sites.len()];
        build(&mut sites, &mut boxes, 0, 0);
        Self { sites, boxes }
    }

    /// The graded size at `p`, at most `h`.
    fn at(&self, p: Point3, h: f64) -> f64 {
        fn visit(t: &Sites, p: Point3, lo: usize, hi: usize, best: &mut f64) {
            if lo >= hi {
                return;
            }
            let mid = lo + (hi - lo) / 2;
            let (bmin, bmax, small) = t.boxes[mid];
            let gap = |v: f64, a: f64, b: f64| (a - v).max(0.) + (v - b).max(0.);
            let d = forge_math::Vec3::new(
                gap(p.x, bmin.x, bmax.x),
                gap(p.y, bmin.y, bmax.y),
                gap(p.z, bmin.z, bmax.z),
            );
            if small + GRADE * d.length() >= *best {
                return;
            }
            let (q, s) = t.sites[mid];
            *best = best.min(s + GRADE * p.distance(q));
            visit(t, p, lo, mid, best);
            visit(t, p, mid + 1, hi, best);
        }
        let mut best = h;
        visit(self, p, 0, self.sites.len(), &mut best);
        best
    }
}

impl Sizes {
    pub(super) fn new(faces: BTreeMap<FaceId, f64>) -> Self {
        Self {
            faces,
            grade: false,
            sites: None,
        }
    }
    fn of(&self, f: FaceId) -> Option<f64> {
        self.faces.get(&f).copied()
    }
    /// The target of each facet edge on a sized face.
    fn edges(&self, facets: &[Patch], geo: &Geometry) -> BTreeMap<Edge, f64> {
        let mut out = BTreeMap::new();
        for p in facets {
            if let Some(s) = self.of(geo.boundary.original_faces[p.face.index()]) {
                for e in edges(p.nodes) {
                    let t = out.entry(e).or_insert(s);
                    *t = t.min(s);
                }
            }
        }
        out
    }
    /// The target of any edge from `a` to `b`: its face size if it lies on a sized face, and the
    /// graded field at its midpoint when grading, never past `h`.
    fn target(&self, face: Option<f64>, a: Point3, b: Point3, h: f64) -> f64 {
        let t = face.unwrap_or(h);
        match &self.sites {
            Some(sites) => t.min(sites.at(halfway(a, b), h)),
            None => t,
        }
    }
    /// With `grade`, these sizes with their graded field built on `boundary`'s nodes.
    fn graded(&self, boundary: &Boundary) -> Self {
        let mut out = self.clone();
        if !self.grade || self.faces.is_empty() {
            return out;
        }
        let mut sites = Vec::new();
        let mut seen = BTreeSet::new();
        for (t, f) in boundary.triangles.iter().zip(&boundary.face_of) {
            let Some(s) = self.of(boundary.original_faces[f.index()]) else {
                continue;
            };
            for &n in t {
                if seen.insert((n, s.to_bits())) {
                    sites.push((boundary.nodes[n as usize], s));
                }
            }
        }
        let sites = Sites::new(sites);
        out.sites = Some(sites);
        out
    }
    fn smallest(&self) -> Option<f64> {
        self.faces.values().copied().reduce(f64::min)
    }
}

/// Automatic sizes for curved faces of small radius, a half radius each (an edge then spans
/// under 30 degrees of arc): fillets, small bores, a torus's tube. None reaches past `h`.
fn curvature_sizes(body: &Body, h: f64) -> BTreeMap<FaceId, f64> {
    use forge_geom::Surface;
    let mut out = BTreeMap::new();
    for id in body.face_ids() {
        let radius = match &body.face(id).surface {
            Surface::Cylinder(c) => c.radius,
            Surface::Sphere(s) => s.radius,
            Surface::Torus(t) => t.minor,
            _ => continue,
        };
        let s = radius * 0.5;
        if s.is_finite() && s > 0. && s < h {
            out.insert(id, s);
        }
    }
    out
}

fn sizes_of(study: &Study, selectors: &[BTreeSet<FaceId>]) -> Sizes {
    let mut map = BTreeMap::new();
    if study.refine.is_some() {
        for &f in &selectors[2] {
            map.insert(f, study.local_h);
        }
    }
    for (&f, &s) in &study.face_sizes {
        let t = map.entry(f).or_insert(s);
        *t = t.min(s);
    }
    Sizes::new(map)
}

pub(super) fn mesh(study: &Study, body: &Body, selectors: &[BTreeSet<FaceId>]) -> Result<Mesh, String> {
    if selectors.len() < 2 + usize::from(study.refine.is_some()) {
        return Err("missing CAD face selection for solid mesh".into());
    }
    let sizes = sizes_of(study, selectors);
    match mesh_at(study, body, selectors, &sizes, None) {
        Ok(mesh) => Ok(mesh),
        Err(direct) => {
            let Some(coarser) = hierarchy::preferred_coarser_size(study.h) else {
                return Err(direct);
            };
            let mut setup = study.clone();
            setup.h = coarser;
            setup.local_h = (study.local_h * (coarser / study.h)).min(coarser);
            let coarse = Sizes::new(
                sizes
                    .faces
                    .iter()
                    .map(|(&f, &s)| (f, (s * (coarser / study.h)).min(coarser)))
                    .collect(),
            );
            let refined = mesh_at(&setup, body, selectors, &coarse, Some((study, &sizes)))
                .map_err(|e| format!("{direct}; refinement from {coarser} mm: {e}"));
            refined.or_else(|failed| {
                // last: small-radius curved faces sized by their radius, and every cell graded
                // from the sized faces
                let mut auto = sizes.clone();
                for (f, s) in curvature_sizes(body, study.h) {
                    let t = auto.faces.entry(f).or_insert(s);
                    *t = t.min(s);
                }
                auto.grade = true;
                mesh_at(study, body, selectors, &auto, None)
                    .map_err(|e| format!("{failed}; curvature-sized and graded: {e}"))
            })
        }
    }
}
fn mesh_at(
    study: &Study,
    body: &Body,
    selectors: &[BTreeSet<FaceId>],
    sizes: &Sizes,
    fine: Option<(&Study, &Sizes)>,
) -> Result<Mesh, String> {
    let (requested, wanted) = fine.unwrap_or((study, sizes));
    let size = wanted.smallest().map_or(requested.h, |s| requested.h.min(s));
    let chord = (size * 0.03)
        .min(body.faces_box().diagonal() * 0.002)
        .max(tol::LINEAR);
    let mut failures = Vec::new();
    if fine.is_none() {
        let base = boundary::prepare(body, chord)?;
        match mesh_boundary(study, &base, selectors, sizes, Sizing::Bisect, None) {
            Ok(mesh) => return Ok(mesh),
            Err(error) => failures.push(error),
        }
    }
    // Extra stations on CAD trim lines and cylindrical generators change the
    // initial simplices. Each alternative must certify the entire volume.
    let sampled = boundary::prepare_solver_sized(body, chord, Some(study.h * 0.8), study.h * 0.7)
        .and_then(|b| mesh_boundary(study, &b, selectors, sizes, Sizing::SeedAndRefine, fine));
    match sampled {
        Ok(mesh) => return Ok(mesh),
        Err(error) => failures.push(format!("sized face and volume sites: {error}")),
    }
    boundary::prepare_sized(body, chord, study.h * 0.8)
        .and_then(|b| mesh_boundary(study, &b, selectors, sizes, Sizing::Refine, fine))
        .map_err(|error| {
            failures.push(format!("sized CAD trim lines: {error}"));
            failures.join("; ")
        })
}
#[derive(Clone, Copy)]
enum Sizing {
    Bisect,
    SeedAndRefine,
    Refine,
}
fn mesh_boundary(
    study: &Study,
    boundary: &Boundary,
    selectors: &[BTreeSet<FaceId>],
    local: &Sizes,
    sizing: Sizing,
    fine: Option<(&Study, &Sizes)>,
) -> Result<Mesh, String> {
    let graded = local.graded(boundary);
    let local = &graded;
    let fill = boundary.fill()?;
    let facets: Vec<_> = fill
        .boundary
        .into_iter()
        .map(|p| Patch {
            nodes: p.nodes,
            face: boundary.face_of[p.parent],
        })
        .collect();
    let represented: BTreeSet<_> = facets
        .iter()
        .map(|p| boundary.original_faces[p.face.index()])
        .collect();
    if selectors
        .iter()
        .any(|set| set.is_empty() || !set.is_subset(&represented))
    {
        return Err("a selected CAD face is missing from the volume mesh".into());
    }
    let mut trims = BTreeMap::new();
    for id in boundary.body.edge_ids() {
        let samples = &boundary.edges[id.index()];
        if samples.nodes.len() != samples.parameters.len() {
            return Err("CAD edge samples have no matching parameters".into());
        }
        for (n, t) in samples.nodes.windows(2).zip(samples.parameters.windows(2)) {
            if n[0] == n[1] {
                continue;
            }
            if trims
                .insert(edge(n[0], n[1]), Trim::new(id, n[0], n[1], t[0], t[1]))
                .is_some()
            {
                return Err("two CAD trim intervals occupy the same volume mesh edge".into());
            }
        }
    }
    let mut region = Region {
        max_cells: MAX_CELLS,
        points: fill
            .points
            .into_iter()
            .map(|p| Point3::new(p.x, p.y, p.z))
            .collect(),
        cells: fill.cells,
        facets,
        trims,
    };
    let geo = Geometry {
        boundary,
        index: Index::new(&boundary.body),
        chord: boundary.chord_mm,
    };
    let start = region.trims.clone();
    region.recover(&geo, &boundary.face_of, &fill.added_boundary_vertices)?;
    if !fill.added_boundary_vertices.is_empty() && region.inverted().is_some() {
        if let Err(why) = region.refill_projected(&geo) {
            // Fill again from the CAD boundary, placing each recovery vertex on the CAD as it
            // is inserted: the cells are then built around where it ends up.
            region.trims = start;
            region
                .fill_placed(&geo, boundary)
                .map_err(|placed| format!("{why}; placed CAD fill: {placed}"))?;
        }
    }
    if matches!(sizing, Sizing::SeedAndRefine) {
        region.seed_interior(&geo, study.h);
    }
    region.repair_before_size(&geo)?;
    if !matches!(sizing, Sizing::Bisect) {
        region.cavity_size(&geo, study, local)?;
    } else {
        region.size(&geo, study, local)?;
    }
    region.repair_after_size(&geo, study, local)?;
    region.compact_free(study.h, |face| local.of(boundary.original_faces[face.index()]))?;
    let mut mesh = region.quadratic(&geo, selectors)?;
    if let Some((fine, fine_local)) = fine {
        forge_fea::inspect_tets(&mesh)?;
        drop(mesh);
        region.max_cells = MAX_NESTED_CELLS;
        region.cavity_size(&geo, fine, fine_local)?;
        region.repair_after_size(&geo, fine, fine_local)?;
        region.compact_free(fine.h, |f| fine_local.of(boundary.original_faces[f.index()]))?;
        mesh = region.quadratic(&geo, selectors)?;
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_geom::{Curve, Surface};
    const SOURCE: &str = "sketch base(on: xy) {\n    section = rect(corner: (0,0), size: (12,6))\n}\nblock = extrude(base, 4)\n";
    #[test]
    fn edge_sizing_preserves_sets_area_and_locality() {
        let (run, _) = forge_lang::run(SOURCE, Default::default(), Default::default());
        assert!(run.ok(), "{:?}", run.errors);
        let body = run.body.as_ref().unwrap();
        let end = |x: f64| {
            body.face_ids()
                .filter(|&id| match &body.face(id).surface {
                    Surface::Plane(p) => {
                        p.normal_vec().get().x.abs() > 0.99 && (p.frame.origin.x - x).abs() < 1e-9
                    }
                    _ => false,
                })
                .collect::<BTreeSet<_>>()
        };
        let fixed = end(0.);
        let loaded = end(12.);
        assert_eq!(fixed.len(), 1);
        assert_eq!(loaded.len(), 1);
        let mut study=super::super::parse("structural\npart = \"block.fg\"\ndomain = \"solid\"\nfixed = \"left\"\nloaded = \"right\"\nforce_n = (1,0,0)\nyoung_mpa = 1000\npoisson = 0.25\nsize_mm = 5\n").unwrap();
        let coarse = mesh(&study, body, &[fixed.clone(), loaded.clone()]).unwrap();
        study.refine = Some("right".into());
        study.local_h = 2.;
        let fine = mesh(&study, body, &[fixed, loaded.clone(), loaded]).unwrap();
        let audit = forge_fea::inspect_tets(&fine).unwrap();
        assert!((audit.volume - 288.).abs() < 1e-8);
        assert!((audit.loaded_area - 24.).abs() < 1e-8);
        assert_eq!(audit.reversed_load_faces, 0);
        assert!(fine.cells.len() > coarse.cells.len());
        assert!(fine.loaded.len() > coarse.loaded.len());
        let mut coarse_interior = false;
        for t in &fine.cells {
            for (i, j) in EDGES {
                let (a, b) = (fine.points[t[i]], fine.points[t[j]]);
                let length = (a - b).length();
                assert!(length <= 5. + 1e-12);
                coarse_interior |= length > 2. && (a.x + b.x) < 12.;
            }
        }
        assert!(coarse_interior);
        for f in &fine.loaded {
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                let (a, b) = (fine.points[f[i]], fine.points[f[j]]);
                assert!((a.x - 12.).abs() < 1e-10);
                assert!((a - b).length() <= 2. + 1e-12);
            }
        }
        assert!(!fine.fixed.is_empty());
        assert!(fine.fixed.iter().all(|&n| fine.points[n].x.abs() < 1e-10));
    }
    #[test]
    fn recursive_recovery_tracks_circle_parameters() {
        let (run, _) = forge_lang::run(
            "sketch base(on: xy) {\n ring = circle((0,0), 4)\n}\nblock = extrude(base, 5)\n",
            Default::default(),
            Default::default(),
        );
        assert!(run.ok(), "{:?}", run.errors);
        let boundary = boundary::prepare(run.body.as_ref().unwrap(), 0.05).unwrap();
        let id = boundary
            .body
            .edge_ids()
            .find(|&id| matches!(boundary.body.edge(id).curve, Curve::Circle(_)))
            .unwrap();
        let sample = &boundary.edges[id.index()];
        let (a, b) = (sample.nodes[0], sample.nodes[1]);
        let (lo, hi) = (sample.parameters[0], sample.parameters[1]);
        let e = edge(a, b);
        let mut region = Region {
            max_cells: MAX_CELLS,
            points: boundary.nodes.clone(),
            cells: vec![],
            facets: vec![],
            trims: BTreeMap::from([(e, Trim::new(id, a, b, lo, hi))]),
        };
        let first = region.points.len() as u32;
        region.points.extend([Point3::ORIGIN; 2]);
        let geo = Geometry {
            boundary: &boundary,
            index: Index::new(&boundary.body),
            chord: 0.05,
        };
        let parents = sample
            .faces
            .map(|id| boundary.face_of.iter().position(|f| *f == id).unwrap());
        let insertion = |node, edge| forge_fea::BoundaryVertex {
            node,
            source: forge_fea::BoundarySource::Edge {
                edge,
                fraction: 0.5,
                parents,
            },
        };
        region
            .recover(
                &geo,
                &boundary.face_of,
                &[insertion(first, [a, b]), insertion(first + 1, [a, first])],
            )
            .unwrap();
        let curve = &boundary.body.edge(id).curve;
        let mid = lo.midpoint(hi);
        assert_eq!(region.points[first as usize], curve.eval(mid));
        assert_eq!(region.points[first as usize + 1], curve.eval(lo.midpoint(mid)));
        assert!(
            region.points[first as usize]
                .distance(halfway(region.points[a as usize], region.points[b as usize]))
                > 1e-5
        );
        assert_eq!(region.trims.len(), 3);
    }
}

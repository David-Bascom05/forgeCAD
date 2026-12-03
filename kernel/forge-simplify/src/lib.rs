//! Recognize removable geometric details on a finished solid. The result is a set of
//! named faces for the direct-edit healer, independent of the source's modeling history.
use forge_geom::{CurveGeom, Cylinder, Surface, SurfaceGeom};
use forge_math::tol;
use forge_topo::{Body, EdgeId, FaceId, LoopId, Name};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq)]
pub struct Bore {
    pub diameter: f64,
    /// Every face along the passage, including pieces on either side of an imported seam.
    pub walls: Vec<Name>,
    /// The supporting faces on either end. These are retrimmed by a fill.
    pub ends: [Name; 2],
}

fn wall(body: &Body, id: FaceId) -> Option<&Cylinder> {
    let face = body.face(id);
    match &face.surface {
        Surface::Cylinder(cylinder) if !face.same_sense => Some(cylinder),
        _ => None,
    }
}

fn coaxial(a: &Cylinder, b: &Cylinder) -> bool {
    a.frame.z().cross(b.frame.z()).length() <= tol::ANGULAR
        && a.frame.z().cross(b.frame.origin - a.frame.origin).length() <= tol::LINEAR
        && (a.radius - b.radius).abs() <= tol::LINEAR
}

fn edge_faces(body: &Body, edge: EdgeId) -> impl Iterator<Item = FaceId> + '_ {
    body.edge(edge).coedges.iter().map(|&c| body.coedge_face(c))
}

fn rim(body: &Body, edge: EdgeId, face: FaceId, cylinder: &Cylinder) -> Option<LoopId> {
    let support = body.face(face);
    let Surface::Plane(plane) = &support.surface else {
        return None;
    };
    if plane.frame.z().cross(cylinder.frame.z()).length() > tol::ANGULAR {
        return None;
    }
    support
        .loops
        .iter()
        .skip(1)
        .copied()
        .find(|&l| body.lp(l).coedges().any(|c| body.coedge(c).edge == edge))
}

/// Find bores with exactly two complete, distinct openings in planar faces.
/// Counterbores, blind holes and intersecting passages are left for more specific recognizers.
pub fn through_bores(body: &Body) -> Vec<Bore> {
    let mut visited = BTreeSet::new();
    let mut bores = Vec::new();
    for id in body.face_ids() {
        let Some(cylinder) = wall(body, id) else { continue };
        if !visited.insert(id) {
            continue;
        }
        let mut group = BTreeSet::from([id]);
        let mut todo = vec![id];
        let mut rims = BTreeSet::new();
        let mut complete = true;
        while let Some(current) = todo.pop() {
            for edge in body
                .face(current)
                .loops
                .iter()
                .flat_map(|&l| body.lp(l).coedges().map(|c| body.coedge(c).edge))
            {
                let mut adjacent = edge_faces(body, edge);
                let Some(other) = adjacent.find(|&f| f != current) else {
                    // A periodic seam can be used twice by the same face.
                    complete &= body.edge(edge).coedges.len() == 2;
                    continue;
                };
                if wall(body, other).is_some_and(|next| coaxial(cylinder, next)) {
                    if group.insert(other) {
                        visited.insert(other);
                        todo.push(other);
                    }
                } else if let Some(l) = rim(body, edge, other, cylinder) {
                    rims.insert((other, l));
                } else {
                    complete = false;
                }
            }
        }
        if !complete || rims.len() != 2 {
            continue;
        }
        let mut ends = rims.iter();
        let (a, _) = *ends.next().expect("two bore rims");
        let (b, _) = *ends.next().expect("two bore rims");
        if a == b
            || !rims.iter().all(|&(face, l)| {
                body.lp(l)
                    .coedges()
                    .all(|c| edge_faces(body, body.coedge(c).edge).any(|f| f != face && group.contains(&f)))
            })
        {
            continue;
        }
        let mut walls: Vec<_> = group.iter().map(|&f| body.face(f).name).collect();
        walls.sort_unstable();
        bores.push(Bore {
            diameter: 2.0 * cylinder.radius,
            walls,
            ends: [body.face(a).name, body.face(b).name],
        });
    }
    bores.sort_by(|a, b| a.walls.cmp(&b.walls));
    bores
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanarDetail {
    pub pocket: bool,
    /// Diagonal of the detail's box in its support frame.
    pub diagonal: f64,
    pub faces: Vec<Name>,
    pub support: Name,
}

/// Find straight-edged planar depressions and protrusions whose whole boundary is one
/// inner loop of a retained planar face. A through cut or a feature touching the outside
/// of the support has additional boundary edges and is left alone.
pub fn planar_details(body: &Body) -> Vec<PlanarDetail> {
    let mut details = Vec::new();
    for id in body.face_ids() {
        let support = body.face(id);
        let Surface::Plane(plane) = &support.surface else {
            continue;
        };
        for &inner in support.loops.iter().skip(1) {
            let Some((faces, bounds)) = bounded_planar_faces(body, id, inner, &plane.frame) else {
                continue;
            };
            if bounds.z.lo < -tol::LINEAR && bounds.z.hi > tol::LINEAR {
                continue;
            }
            let below = bounds.z.lo < -tol::LINEAR;
            let above = bounds.z.hi > tol::LINEAR;
            if !below && !above {
                continue;
            }
            let pocket = below == support.same_sense;
            let size = forge_math::Vec3::new(bounds.x.width(), bounds.y.width(), bounds.z.width());
            details.push(PlanarDetail {
                pocket,
                diagonal: size.length(),
                faces,
                support: support.name,
            });
        }
    }
    details.sort_by(|a, b| a.faces.cmp(&b.faces));
    details
}

fn bounded_planar_faces(
    body: &Body,
    support: FaceId,
    inner: LoopId,
    frame: &forge_math::Frame,
) -> Option<(Vec<Name>, forge_math::interval::Box3)> {
    use forge_geom::Curve;
    use forge_math::interval::Box3;
    let rim: BTreeSet<_> = body.lp(inner).coedges().map(|c| body.coedge(c).edge).collect();
    let mut unseen = rim.clone();
    let mut faces = BTreeSet::new();
    let mut todo: Vec<_> = rim
        .iter()
        .filter_map(|&edge| edge_faces(body, edge).find(|&face| face != support))
        .collect();
    let mut bounds = Box3::EMPTY;
    while let Some(id) = todo.pop() {
        if !faces.insert(id) {
            continue;
        }
        let face = body.face(id);
        if !matches!(face.surface, Surface::Plane(_)) {
            return None;
        }
        for &loop_id in &face.loops {
            for c in body.lp(loop_id).coedges() {
                let edge = body.coedge(c).edge;
                let e = body.edge(edge);
                if !matches!(e.curve, Curve::Line(_)) {
                    return None;
                }
                bounds.include(frame.point_to_local(body.vertex(e.start).point));
                let next = edge_faces(body, edge).find(|&other| other != id)?;
                if next == support {
                    if !rim.contains(&edge) {
                        return None;
                    }
                    unseen.remove(&edge);
                } else if !faces.contains(&next) {
                    todo.push(next);
                }
            }
        }
    }
    if !unseen.is_empty() || bounds.is_empty() {
        return None;
    }
    let mut names: Vec<_> = faces.iter().map(|&f| body.face(f).name).collect();
    names.sort_unstable();
    Some((names, bounds))
}

/// A connected set of blend faces: rolling-ball rounds and fillets (constant or variable radius)
/// and the corner patches where they meet. They are removed together or not at all.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendGroup {
    /// The largest radius of any blend in the group.
    pub radius: f64,
    /// The smallest.
    pub smallest: f64,
    pub faces: Vec<Name>,
    /// The kept faces the blends roll on. Their surfaces are extended to close the gap.
    pub supports: Vec<Name>,
}

/// Whether the two faces at `edge` meet tangentially along it, by the kernel's own rule for a
/// blend of radius `radius` (fillet.rs `is_smooth`): the normals agree to within LINEAR over the
/// radius, at points through the edge's interior.
fn smooth(body: &Body, edge: EdgeId, radius: f64) -> bool {
    let e = body.edge(edge);
    let faces: Vec<FaceId> = e.coedges.iter().map(|&c| body.coedge_face(c)).collect();
    let [a, b] = faces[..] else { return false };
    if a == b {
        return false;
    }
    (1..6).all(|i| {
        let t = e.range.lo + e.range.width() * (i as f64 / 6.0);
        let p = e.curve.eval(t);
        match (body.face_normal_at(a, p), body.face_normal_at(b, p)) {
            (Some(na), Some(nb)) => na.cross(nb).length() * radius <= tol::LINEAR && na.dot(nb) > 0.0,
            _ => false,
        }
    })
}

/// A blend face's radius (the largest, for a varying one), and whether a spring may be `edge`:
/// a ruling of a cylinder, a circle of latitude of a torus, any edge of a kernel blend.
/// Whether an edge may be a blend's spring.
type Spring<'a> = Box<dyn Fn(EdgeId) -> bool + 'a>;

fn blend_radius(body: &Body, id: FaceId) -> Option<(f64, Spring<'_>)> {
    use forge_geom::Curve;
    let face = body.face(id);
    match &face.surface {
        Surface::Cylinder(c) => {
            let axis = c.frame.z();
            Some((
                c.radius,
                Box::new(move |e| match &body.edge(e).curve {
                    Curve::Line(l) => l.dir.cross(axis).length() <= tol::ANGULAR,
                    _ => false,
                }),
            ))
        }
        Surface::Torus(t) => {
            let (axis, origin) = (t.frame.z(), t.frame.origin);
            Some((
                t.minor,
                Box::new(move |e| match &body.edge(e).curve {
                    Curve::Circle(c) => {
                        c.frame.z().cross(axis).length() <= tol::ANGULAR
                            && axis.cross(c.frame.origin - origin).length() <= tol::LINEAR
                    }
                    _ => false,
                }),
            ))
        }
        Surface::Procedural(p) => {
            let any = p.as_any()?;
            let radius = if let Some(pipe) = any.downcast_ref::<forge_geom::blend::Pipe>() {
                pipe.radius
            } else if let Some(conic) = any.downcast_ref::<forge_geom::blend::ConicPipe>() {
                conic.radius()
            } else {
                any.downcast_ref::<forge_geom::varblend::VarBlend>()?.radii().1
            };
            Some((radius, Box::new(|_| true)))
        }
        _ => None,
    }
}

/// A face whose every edge meets a blend smoothly: a ball where three rounds meet, or a kernel
/// corner patch.
fn corner(body: &Body, id: FaceId) -> bool {
    match &body.face(id).surface {
        Surface::Sphere(_) => true,
        Surface::Procedural(p) => p.kind() == "corner patch",
        _ => false,
    }
}

fn face_edges(body: &Body, id: FaceId) -> impl Iterator<Item = EdgeId> + '_ {
    body.face(id)
        .loops
        .iter()
        .flat_map(move |&l| body.lp(l).coedges().map(move |c| body.coedge(c).edge))
}

fn other_face(body: &Body, edge: EdgeId, face: FaceId) -> Option<FaceId> {
    edge_faces(body, edge).find(|&f| f != face)
}

/// Find rounds and fillets: faces on a cylinder, torus or kernel blend surface that meet two or
/// more neighbours tangentially along their springs, and the corner patches between them, in
/// connected groups. Blends of at most `limit` and larger ones are grouped apart, so a larger
/// blend is a support of the smaller ones it meets. A full round (its springs on opposite sides)
/// has no corner to restore and is not a blend here.
pub fn blends(body: &Body, limit: f64) -> Vec<BlendGroup> {
    blends_except(body, limit, &BTreeSet::new())
}

/// `blends`, with the faces in `except` taken as supports, never as blends.
pub fn blends_except(body: &Body, limit: f64, except: &BTreeSet<Name>) -> Vec<BlendGroup> {
    let mut radius: Vec<Option<f64>> = vec![None; body.faces.len()];
    for id in body.face_ids().filter(|&f| !except.contains(&body.face(f).name)) {
        let Some((r, spring)) = blend_radius(body, id) else {
            continue;
        };
        let springs: Vec<EdgeId> = face_edges(body, id)
            .filter(|&e| spring(e) && smooth(body, e, r))
            .collect();
        let mut tangent = BTreeSet::new();
        for &e in &springs {
            if let Some(f) = other_face(body, e, id) {
                tangent.insert(f);
            }
        }
        if springs.len() < 2 || tangent.len() < 2 || full_round(body, id, &springs) {
            continue;
        }
        radius[id.index()] = Some(r);
    }
    // corner patches between blends, of the largest radius they meet
    let mut corners = vec![false; body.faces.len()];
    let candidates: Vec<FaceId> = body
        .face_ids()
        .filter(|&f| radius[f.index()].is_none() && corner(body, f) && !except.contains(&body.face(f).name))
        .collect();
    for id in candidates {
        let mut r = 0.0f64;
        let all = face_edges(body, id).all(|e| {
            other_face(body, e, id).is_some_and(|g| match radius[g.index()] {
                Some(rg) => {
                    r = r.max(rg);
                    smooth(body, e, rg)
                }
                None => false,
            })
        });
        if all {
            if let Surface::Sphere(s) = &body.face(id).surface {
                r = r.max(s.radius);
            }
            corners[id.index()] = true;
            radius[id.index()] = Some(r);
        }
    }
    let mut seen = vec![false; body.faces.len()];
    let mut groups = Vec::new();
    for start in body.face_ids() {
        if radius[start.index()].is_none() || seen[start.index()] {
            continue;
        }
        seen[start.index()] = true;
        let (mut faces, mut supports) = (BTreeSet::new(), BTreeSet::new());
        let (mut largest, mut smallest) = (0.0f64, f64::INFINITY);
        let mut todo = vec![start];
        while let Some(f) = todo.pop() {
            faces.insert(body.face(f).name);
            largest = largest.max(radius[f.index()].unwrap_or(0.0));
            if !corners[f.index()] {
                smallest = smallest.min(radius[f.index()].unwrap_or(f64::INFINITY));
            }
            for e in face_edges(body, f) {
                let Some(g) = other_face(body, e, f) else { continue };
                let small = |r: Option<f64>| r.map(|r| r <= limit);
                if radius[g.index()].is_some() && small(radius[g.index()]) == small(radius[f.index()]) {
                    if !seen[g.index()] {
                        seen[g.index()] = true;
                        todo.push(g);
                    }
                } else {
                    supports.insert(body.face(g).name);
                }
            }
        }
        groups.push(BlendGroup {
            radius: largest,
            smallest: smallest.min(largest),
            faces: faces.into_iter().collect(),
            supports: supports.into_iter().collect(),
        });
    }
    groups.sort_by(|a, b| a.faces.cmp(&b.faces));
    groups
}

/// Whether the face's springs meet supports facing opposite ways: a full round across a rib or
/// slot, with no edge for the supports to meet in.
fn full_round(body: &Body, id: FaceId, springs: &[EdgeId]) -> bool {
    let normals: Vec<forge_math::UnitVec3> = springs
        .iter()
        .filter_map(|&e| {
            let x = body.edge(e);
            body.face_normal_at(id, x.curve.eval(x.range.mid()))
        })
        .collect();
    normals
        .iter()
        .any(|a| normals.iter().any(|b| a.dot(*b) <= -1.0 + tol::ANGULAR.sqrt()))
}

/// A connected set of chamfers: flat or conical strips cut across an edge between two faces,
/// and the corner faces where three of them meet.
#[derive(Debug, Clone, PartialEq)]
pub struct ChamferGroup {
    /// The largest chamfer distance in the group: how far a strip's edge lies from the other face
    /// it was cut between.
    pub size: f64,
    pub faces: Vec<Name>,
    /// Each strip and the two faces it was cut between (a corner face has none).
    pub strips: Vec<(Name, [Name; 2])>,
    /// Whether the chamfers cut convex edges (material comes back when they go) or concave ones.
    pub convex: bool,
}

/// How faces meet along an edge at its middle: tangent (None), convex (Some(true)) or concave.
fn crease(body: &Body, edge: EdgeId) -> Option<bool> {
    let e = body.edge(edge);
    let [c1, c2] = e.coedges[..] else { return None };
    let d = e.curve.deriv(e.range.mid());
    let n1 = body.face_normal_at(body.coedge_face(c1), d.p)?;
    let n2 = body.face_normal_at(body.coedge_face(c2), d.p)?;
    if n1.cross(n2).length() <= tol::ANGULAR {
        return None;
    }
    // a face lies to the left of its coedges seen from outside
    let along = if body.coedge(c1).forward { d.d1 } else { -d.d1 };
    Some(n1.cross(along).dot(n2.get()) <= 0.0)
}

/// How far the edge's points lie from a face's surface, at most.
fn off(body: &Body, edge: EdgeId, face: FaceId) -> f64 {
    let s = &body.face(face).surface;
    body.edge_points(edge, 8)
        .into_iter()
        .map(|p| p.distance(s.eval(s.project(p))))
        .fold(0.0, f64::max)
}

/// A strip on a plane or cone between two faces it was cut across: its two sides (edges to two
/// other faces, creased alike, sharing no vertex unless closed), each face's normal turned less
/// than a right angle from the strip's, and the chamfer distance. The pair with the least
/// distance, where there is a choice.
fn chamfer_strip(body: &Body, id: FaceId) -> Option<([FaceId; 2], f64, bool)> {
    let face = body.face(id);
    if !matches!(face.surface, Surface::Plane(_) | Surface::Cone(_)) {
        return None;
    }
    let mut es: Vec<EdgeId> = face_edges(body, id).collect();
    es.sort_unstable();
    es.dedup();
    if es.len() > 4 {
        return None;
    }
    let mut best: Option<([FaceId; 2], f64, bool)> = None;
    for (i, &a) in es.iter().enumerate() {
        for &b in &es[i + 1..] {
            let (Some(fa), Some(fb)) = (other_face(body, a, id), other_face(body, b, id)) else {
                continue;
            };
            let (ea, eb) = (body.edge(a), body.edge(b));
            let closed = ea.start == ea.end && eb.start == eb.end;
            let touch = [ea.start, ea.end].iter().any(|v| *v == eb.start || *v == eb.end);
            if fa == fb || (touch && !closed) {
                continue;
            }
            let (Some(ca), Some(cb)) = (crease(body, a), crease(body, b)) else {
                continue;
            };
            if ca != cb || !turned_less(body, id, a, fa) || !turned_less(body, id, b, fb) {
                continue;
            }
            let size = off(body, a, fb).max(off(body, b, fa));
            if best.is_none_or(|(_, s, _)| size < s) {
                best = Some(([fa, fb], size, ca));
            }
        }
    }
    best
}

/// Whether, at the edge's middle, `support`'s normal is less than a right angle from `face`'s.
fn turned_less(body: &Body, face: FaceId, edge: EdgeId, support: FaceId) -> bool {
    let e = body.edge(edge);
    let p = e.curve.eval(e.range.mid());
    match (body.face_normal_at(face, p), body.face_normal_at(support, p)) {
        (Some(a), Some(b)) => a.dot(b.get()) > tol::ANGULAR,
        _ => false,
    }
}

/// Find chamfers of at most `limit`: strips on a plane or cone cut across an edge, and the
/// three-sided corners between them, in connected groups. Faces in `except` are never chamfers.
pub fn chamfers(body: &Body, limit: f64, except: &BTreeSet<Name>) -> Vec<ChamferGroup> {
    let mut strip: Vec<Option<([FaceId; 2], f64, bool)>> = vec![None; body.faces.len()];
    for id in body.face_ids().filter(|&f| !except.contains(&body.face(f).name)) {
        strip[id.index()] = chamfer_strip(body, id).filter(|&(_, size, _)| size <= limit);
    }
    // a strip whose support is another strip is not cut between two faces
    let ids: Vec<FaceId> = body.face_ids().collect();
    for &id in &ids {
        if let Some((s, _, _)) = strip[id.index()]
            && s.iter().any(|g| strip[g.index()].is_some())
        {
            strip[id.index()] = None;
        }
    }
    let mut corner = vec![false; body.faces.len()];
    for &id in &ids {
        let face = body.face(id);
        let es: Vec<EdgeId> = face_edges(body, id).collect();
        corner[id.index()] = strip[id.index()].is_none()
            && !except.contains(&face.name)
            && matches!(face.surface, Surface::Plane(_))
            && face.loops.len() == 1
            && es.len() == 3
            && es
                .iter()
                .all(|&e| other_face(body, e, id).is_some_and(|g| strip[g.index()].is_some()));
    }
    let member = |f: FaceId| strip[f.index()].is_some() || corner[f.index()];
    let mut seen = vec![false; body.faces.len()];
    let mut groups = Vec::new();
    for &start in &ids {
        if !member(start) || seen[start.index()] {
            continue;
        }
        seen[start.index()] = true;
        let mut todo = vec![start];
        let (mut faces, mut strips) = (BTreeSet::new(), Vec::new());
        let (mut size, mut convex) = (0.0f64, true);
        while let Some(f) = todo.pop() {
            faces.insert(body.face(f).name);
            if let Some(([a, b], s, c)) = strip[f.index()] {
                size = size.max(s);
                convex &= c;
                strips.push((body.face(f).name, [body.face(a).name, body.face(b).name]));
            }
            for e in face_edges(body, f) {
                if let Some(g) = other_face(body, e, f)
                    && member(g)
                    && !seen[g.index()]
                {
                    seen[g.index()] = true;
                    todo.push(g);
                }
            }
        }
        strips.sort_unstable();
        groups.push(ChamferGroup {
            size,
            faces: faces.into_iter().collect(),
            strips,
            convex,
        });
    }
    groups.sort_by(|a, b| a.faces.cmp(&b.faces));
    groups
}

/// What a hole is, beyond a plain bore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleKind {
    /// Walls of one diameter, ending in a flat bottom or a drill point, or running through.
    Plain,
    /// A wider bore at a mouth, stepped down to the hole by a flat ring (a spotface is a shallow
    /// one).
    Counterbore,
    /// A cone at a mouth.
    Countersink,
}

/// How a hole ends inside the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bottom {
    Through,
    Flat,
    /// A cone closing to its apex.
    Point,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hole {
    pub kind: HoleKind,
    pub bottom: Bottom,
    /// The largest diameter anywhere along it: a counterbore's or countersink's mouth.
    pub diameter: f64,
    pub faces: Vec<Name>,
    /// The faces it opens into: one for a blind hole, two through.
    pub rims: Vec<Name>,
}

/// A face of a hole about `axis` (a point on it and its direction): a cylinder or cone on the
/// axis whose normal points in towards the axis (the material is outside), or None.
fn hole_wall(body: &Body, id: FaceId, axis: (forge_math::Point3, forge_math::UnitVec3)) -> Option<bool> {
    let face = body.face(id);
    let (o, z) = match &face.surface {
        Surface::Cylinder(c) => (c.frame.origin, c.frame.z()),
        Surface::Cone(c) => (c.frame.origin, c.frame.z()),
        _ => return None,
    };
    if z.cross(axis.1).length() > tol::ANGULAR || axis.1.cross(o - axis.0).length() > tol::LINEAR {
        return None;
    }
    // inward at a point of one of its edges' middles
    let e = body.edge(face_edges(body, id).next()?);
    let p = e.curve.eval(e.range.mid());
    let out = (p - axis.0) - axis.1.get() * axis.1.dot(p - axis.0);
    let n = body.face_normal_at(id, p)?;
    Some(n.dot(out) < 0.0 && out.length() > tol::LINEAR)
        .filter(|&inward| inward)
        .map(|_| matches!(face.surface, Surface::Cone(_)))
}

/// Find holes: cavities entered through one inner loop of a face (or two, through) whose walls
/// are cylinders and cones on one axis facing in, with flat rings across the axis (a counterbore's
/// step) and a flat bottom or a drill point. Anything else meeting the walls (a cross hole, a
/// slot) leaves the hole unrecognized.
pub fn holes(body: &Body) -> Vec<Hole> {
    let mut seen = vec![false; body.faces.len()];
    let mut found = Vec::new();
    for start in body.face_ids() {
        let Surface::Cylinder(c) = &body.face(start).surface else {
            continue;
        };
        let axis = (c.frame.origin, c.frame.z());
        if seen[start.index()] || hole_wall(body, start, axis) != Some(false) {
            continue;
        }
        let mut faces = BTreeSet::from([start]);
        let mut rims: BTreeSet<(FaceId, LoopId)> = BTreeSet::new();
        let (mut steps, mut flat, mut cones) = (0usize, false, Vec::new());
        let mut todo = vec![start];
        let mut ok = true;
        while let Some(f) = todo.pop() {
            for e in face_edges(body, f) {
                let Some(g) = other_face(body, e, f) else { continue };
                if faces.contains(&g) {
                    continue;
                }
                if let Some(cone) = hole_wall(body, g, axis) {
                    if cone {
                        cones.push(g);
                    }
                    faces.insert(g);
                    todo.push(g);
                    continue;
                }
                let face = body.face(g);
                let Surface::Plane(plane) = &face.surface else {
                    ok = false;
                    continue;
                };
                if plane.frame.z().cross(axis.1).length() > tol::ANGULAR {
                    ok = false;
                    continue;
                }
                // its outer loop all hole wall: a bottom or a step; else the hole opens into it
                let outer = face.loops[0];
                let walled = body.lp(outer).coedges().all(|c| {
                    other_face(body, body.coedge(c).edge, g)
                        .is_some_and(|h| hole_wall(body, h, axis).is_some())
                });
                if walled {
                    if face.loops.len() > 1 {
                        steps += 1;
                    } else {
                        flat = true;
                    }
                    faces.insert(g);
                    todo.push(g);
                    continue;
                }
                let into = face.loops[1..]
                    .iter()
                    .copied()
                    .find(|&l| body.lp(l).coedges().any(|c| body.coedge(c).edge == e));
                match into {
                    Some(l) => {
                        rims.insert((g, l));
                    }
                    None => ok = false,
                }
            }
        }
        faces.iter().for_each(|f| seen[f.index()] = true);
        let distinct: BTreeSet<FaceId> = rims.iter().map(|&(f, _)| f).collect();
        // each mouth a whole loop of its face, opening onto the hole alone
        let whole = rims.iter().all(|&(g, l)| {
            body.lp(l)
                .coedges()
                .all(|c| other_face(body, body.coedge(c).edge, g).is_some_and(|h| faces.contains(&h)))
        });
        if !ok || !whole || rims.is_empty() || rims.len() > 2 || distinct.len() != rims.len() {
            continue;
        }
        let through = rims.len() == 2;
        // a cone closing to a point is a drill point; one meeting a mouth a countersink
        let mut point = false;
        let mut sink = false;
        for &k in &cones {
            let at_rim = face_edges(body, k).any(|e| edge_faces(body, e).any(|h| distinct.contains(&h)));
            let edges: BTreeSet<EdgeId> = face_edges(body, k).collect();
            // its one rim, and at most a seam to the apex
            let closes = body.face(k).loops.len() == 1 && edges.len() <= 2 && !at_rim;
            point |= closes;
            sink |= at_rim;
        }
        let bottom = match (through, flat, point) {
            (true, false, false) => Bottom::Through,
            (false, true, false) => Bottom::Flat,
            (false, false, true) => Bottom::Point,
            _ => continue,
        };
        let kind = match (steps, sink) {
            (0, false) => HoleKind::Plain,
            (_, false) => HoleKind::Counterbore,
            (0, true) => HoleKind::Countersink,
            _ => continue,
        };
        let radius = faces
            .iter()
            .flat_map(|&f| face_edges(body, f))
            .flat_map(|e| body.edge_points(e, 8))
            .map(|p| axis.1.cross(p - axis.0).length())
            .fold(0.0, f64::max);
        let mut names: Vec<Name> = faces.iter().map(|&f| body.face(f).name).collect();
        names.sort_unstable();
        let mut rim_names: Vec<Name> = distinct.iter().map(|&f| body.face(f).name).collect();
        rim_names.sort_unstable();
        found.push(Hole {
            kind,
            bottom,
            diameter: 2.0 * radius,
            faces: names,
            rims: rim_names,
        });
    }
    found.sort_by(|a, b| a.faces.cmp(&b.faces));
    found
}

/// A pocket or boss of any shape: the faces bounded by one inner loop of a face (its support),
/// on a plane or any other surface.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub pocket: bool,
    /// Diagonal of the box round the detail's edges.
    pub diagonal: f64,
    pub faces: Vec<Name>,
    pub support: Name,
    /// Every face and edge flat and straight on a flat support: `planar_details` finds it too.
    pub planar: bool,
    /// Walls standing straight up from a flat support, every other face parallel to it: a
    /// letter of engraved or embossed text, whatever its outline.
    pub prismatic: bool,
}

/// Find pockets and bosses of any shape: for each inner loop of each face, the faces reached
/// from it without crossing that face again. A region that reaches its support anywhere but the
/// loop (a through cut, a detail running off the support's edge) is not a detail, nor one of
/// more than `most` faces.
pub fn details(body: &Body, most: usize) -> Vec<Detail> {
    use forge_math::interval::Box3;
    let mut out = Vec::new();
    for id in body.face_ids() {
        let support = body.face(id);
        for &inner in support.loops.iter().skip(1) {
            let rim: BTreeSet<EdgeId> = body.lp(inner).coedges().map(|c| body.coedge(c).edge).collect();
            let mut faces = BTreeSet::new();
            let mut todo: Vec<FaceId> = rim.iter().filter_map(|&e| other_face(body, e, id)).collect();
            let mut ok = !todo.is_empty();
            while let Some(f) = todo.pop() {
                if !ok || !faces.insert(f) {
                    continue;
                }
                if faces.len() > most {
                    ok = false;
                    break;
                }
                for e in face_edges(body, f) {
                    match other_face(body, e, f) {
                        Some(g) if g == id => ok &= rim.contains(&e),
                        Some(g) if !faces.contains(&g) => todo.push(g),
                        _ => {}
                    }
                }
            }
            if !ok || faces.is_empty() {
                continue;
            }
            // the side of the support it lies on, at the point of it farthest from the support
            let surface = &support.surface;
            let mut bounds = Box3::EMPTY;
            let (mut far, mut side) = (0.0f64, 0.0f64);
            for &f in &faces {
                for e in face_edges(body, f) {
                    for p in body.edge_points(e, 8) {
                        bounds.include(p);
                        let foot = surface.eval(surface.project(p));
                        let d = p.distance(foot);
                        if d > far
                            && let Some(n) = body.face_normal_at(id, foot)
                        {
                            far = d;
                            side = n.dot(p - foot);
                        }
                    }
                }
            }
            if far <= tol::LINEAR {
                continue;
            }
            let flat = |f: FaceId| matches!(body.face(f).surface, Surface::Plane(_));
            let straight = |f: FaceId| {
                face_edges(body, f).all(|e| matches!(body.edge(e).curve, forge_geom::Curve::Line(_)))
            };
            let planar =
                matches!(surface, Surface::Plane(_)) && faces.iter().all(|&f| flat(f) && straight(f));
            let prismatic = match surface {
                Surface::Plane(p) => {
                    let z = p.frame.z();
                    faces.iter().all(|&f| {
                        face_edges(body, f).all(|e| {
                            let x = body.edge(e);
                            let q = x.curve.eval(x.range.mid());
                            body.face_normal_at(f, q).is_some_and(|n| {
                                let along = n.dot(z.get()).abs();
                                along <= tol::ANGULAR || (along - 1.0).abs() <= tol::ANGULAR
                            })
                        })
                    })
                }
                _ => false,
            };
            let mut names: Vec<Name> = faces.iter().map(|&f| body.face(f).name).collect();
            names.sort_unstable();
            out.push(Detail {
                pocket: side < 0.0,
                diagonal: forge_math::Vec3::new(bounds.x.width(), bounds.y.width(), bounds.z.width())
                    .length(),
                faces: names,
                support: support.name,
                planar,
                prismatic,
            });
        }
    }
    out.sort_by(|a, b| a.faces.cmp(&b.faces));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::{Frame, Point2};
    use forge_ops::{FilletEdge, Profile, extrude, fillet};

    fn plate(loops: Vec<forge_ops::ProfileLoop>) -> Body {
        extrude(
            &Profile {
                plane: Frame::WORLD,
                loops,
            },
            8.0,
            1,
        )
        .unwrap()
    }

    fn rounded(b: &Body, picks: &[(EdgeId, f64)]) -> Body {
        let edges: Vec<FilletEdge> = picks
            .iter()
            .map(|&(edge, r)| FilletEdge {
                edge,
                radius: r.into(),
            })
            .collect();
        fillet(b, &edges, 2).unwrap()
    }

    #[test]
    fn rounds_are_grouped_by_what_they_meet() {
        let b = plate(vec![Profile::rectangle(Point2::ORIGIN, 20.0, 10.0, 0)]);
        assert!(blends(&b, 100.0).is_empty());
        let all: Vec<(EdgeId, f64)> = b.edge_ids().map(|e| (e, 1.5)).collect();
        let f = rounded(&b, &all);
        let groups = blends(&f, 100.0);
        // twelve rounds and eight balls, all one group rolling on the six sides
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].faces.len(), 20);
        assert_eq!(groups[0].supports.len(), 6);
        assert_eq!((groups[0].smallest, groups[0].radius), (1.5, 1.5));
    }

    #[test]
    fn larger_blends_are_supports_of_smaller_ones() {
        let b = plate(vec![Profile::rectangle(Point2::ORIGIN, 20.0, 10.0, 0)]);
        let vertical: Vec<EdgeId> = b
            .edge_ids()
            .filter(|&e| {
                let x = b.edge(e);
                (b.vertex(x.start).point - b.vertex(x.end).point).z.abs() > 1.0
            })
            .collect();
        let f = rounded(&b, &vertical.iter().map(|&e| (e, 3.0)).collect::<Vec<_>>());
        let top = f
            .face_by_name(forge_topo::Name::feature(1).with_str("end"))
            .unwrap();
        let rim: Vec<(EdgeId, f64)> = face_edges(&f, top).map(|e| (e, 1.0)).collect();
        let g = rounded(&f, &rim);
        let small = blends(&g, 2.0);
        let rims: Vec<_> = small.iter().filter(|x| x.radius <= 2.0).collect();
        assert_eq!(rims.len(), 1);
        assert_eq!(rims[0].faces.len(), 8);
        // the r = 3 corners are kept apart, one group each, and the r = 1 rim rolls on them
        assert_eq!(small.iter().filter(|x| x.radius == 3.0).count(), 4);
        assert_eq!(blends(&g, 3.0).len(), 1);
    }

    /// A slot from (10, 10) to (30, 10), 6 wide.
    fn slot() -> forge_ops::ProfileLoop {
        use forge_ops::Segment;
        let pi = std::f64::consts::PI;
        let segs = vec![
            Segment::Line {
                a: Point2::new(10.0, 7.0),
                b: Point2::new(30.0, 7.0),
            },
            Segment::Arc {
                center: Point2::new(30.0, 10.0),
                radius: 3.0,
                start: -pi / 2.0,
                sweep: pi,
            },
            Segment::Line {
                a: Point2::new(30.0, 13.0),
                b: Point2::new(10.0, 13.0),
            },
            Segment::Arc {
                center: Point2::new(10.0, 10.0),
                radius: 3.0,
                start: pi / 2.0,
                sweep: pi,
            },
        ];
        forge_ops::ProfileLoop::new(segs.into_iter().zip(50..).collect())
    }

    #[test]
    fn a_full_round_is_not_a_blend() {
        // a slot's half-round ends have no corner to restore; a bore's wall has no springs
        let b = plate(vec![
            Profile::rectangle(Point2::ORIGIN, 40.0, 20.0, 0),
            slot(),
            Profile::circle(Point2::new(35.0, 4.0), 2.0, 60),
        ]);
        assert!(blends(&b, 100.0).is_empty());
        // a rounded corner of an outline is a blend between its sides
        let b = plate(vec![Profile::rounded_rectangle(
            Point2::ORIGIN,
            40.0,
            20.0,
            2.0,
            0,
        )]);
        let corners = blends(&b, 100.0);
        assert_eq!(corners.len(), 4);
        assert!(corners.iter().all(|g| g.radius == 2.0 && g.supports.len() == 4));
    }

    #[test]
    fn chamfers_are_found_with_the_faces_they_cut_between() {
        use forge_ops::{ChamferSize, chamfer};
        let b = plate(vec![Profile::rectangle(Point2::ORIGIN, 20.0, 10.0, 0)]);
        assert!(chamfers(&b, 100.0, &BTreeSet::new()).is_empty());
        let all: Vec<Name> = b.edge_ids().map(|e| b.edge(e).name).collect();
        let c = chamfer(&b, &all, ChamferSize::Equal(1.5), 2).unwrap();
        let groups = chamfers(&c, 2.0, &BTreeSet::new());
        // twelve strips and eight corners, one group, back to the box
        assert_eq!(groups.len(), 1);
        assert_eq!((groups[0].faces.len(), groups[0].strips.len()), (20, 12));
        assert!(groups[0].convex && (groups[0].size - 1.5).abs() < 1e-9);
        assert!(chamfers(&c, 1.0, &BTreeSet::new()).is_empty());
        let faces = &groups[0].faces;
        let healed = forge_ops::delete_strips(&c, faces, &groups[0].strips).unwrap();
        assert_eq!(healed.face_ids().count(), 6);
        let v = forge_topo::mass::mass(&healed).unwrap().volume;
        assert!((v - 1600.0).abs() < 1e-9, "{v}");
        // nor is a box's own face, nor a slot's floor
        let slotted = plate(vec![Profile::rectangle(Point2::ORIGIN, 40.0, 20.0, 0), slot()]);
        assert!(chamfers(&slotted, 100.0, &BTreeSet::new()).is_empty());
    }
}

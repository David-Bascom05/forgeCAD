//! Geometry-independent Tet4 fill. An unconstrained Delaunay complex is an
//! intermediate only: missing boundary constraints never become solver cells.
mod cavity;
mod delaunay;
mod flips;
mod recover;
mod segments;

use forge_math::{
    Point2, Point3, Vec3,
    exact::Dy,
    predicates::{insphere, orient2d, orient3d},
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, PartialEq)]
pub struct BoundaryFacet {
    /// Outward oriented, using indices into the returned points.
    pub nodes: [u32; 3],
    /// Input facet index. A coplanar recovery may use a representative of its
    /// owner patch when the diagonal changed.
    pub parent: usize,
}

#[derive(Debug)]
pub enum BoundarySource {
    Edge {
        edge: [u32; 2],
        fraction: f64,
        parents: [usize; 2],
    },
    Facet {
        facet: [u32; 3],
        weights: [f64; 3],
        parent: usize,
    },
}

#[derive(Debug)]
pub struct BoundaryVertex {
    pub node: u32,
    pub source: BoundarySource,
}

#[derive(Debug)]
pub struct VolumeFill {
    /// The input coordinates in their original order, followed by any new nodes.
    pub points: Vec<Vec3>,
    /// Strictly positive world-coordinate Tet4 simplices.
    pub cells: Vec<[u32; 4]>,
    pub boundary: Vec<BoundaryFacet>,
    /// Recovery vertices in dependency order. Their source IDs precede them.
    pub added_boundary_vertices: Vec<BoundaryVertex>,
}

type Face = [u32; 3];
type Tet = [u32; 4];
const MAX_BOUNDARY_POINTS: usize = 20_000;
const MAX_CERTIFICATE_TESTS: usize = 32_000_000;

fn key(mut face: Face) -> Face {
    face.sort_unstable();
    face
}

fn same_winding(a: Face, b: Face) -> bool {
    a == b || a == [b[1], b[2], b[0]] || a == [b[2], b[0], b[1]]
}

fn opposite(mut face: Face) -> Face {
    face.swap(1, 2);
    face
}

fn tet_faces([a, b, c, d]: Tet) -> [Face; 4] {
    [[b, c, d], [a, d, c], [a, b, d], [a, c, b]]
}

fn point(p: Vec3) -> Point3 {
    Point3::new(p.x, p.y, p.z)
}

fn relative_orientation(points: &[Point3], face: Face, at: Point3) -> f64 {
    let [a, b, c] = face.map(|i| points[i as usize]);
    orient3d(a, b, c, at)
}

struct Soup;
impl Soup {
    fn check(points: &[Vec3], faces: &[Face]) -> Result<(), String> {
        if points.len() < 4
            || points.len() > MAX_BOUNDARY_POINTS
            || faces.len() < 4
            || faces.len() > 2 * MAX_BOUNDARY_POINTS
        {
            return Err(format!(
                "expected a closed volume boundary within the {MAX_BOUNDARY_POINTS}-point fill budget"
            ));
        }
        if points.iter().any(|p| !p.is_finite()) {
            return Err("nonfinite boundary coordinate".into());
        }
        let ordered = |p: Vec3| [p.x, p.y, p.z].map(|x| if x == 0. { 0. } else { x }.to_bits());
        let mut unique = BTreeSet::new();
        if !points.iter().all(|&p| unique.insert(ordered(p))) {
            return Err(
                "boundary contains duplicate points; weld exact coincident vertices before filling".into(),
            );
        }
        let mut unique_faces = BTreeSet::new();
        let mut edges: BTreeMap<[u32; 2], (usize, usize, bool)> = BTreeMap::new();
        let mut adjacent = vec![[None; 3]; faces.len()];
        let mut stars = vec![Vec::new(); points.len()];
        for (i, &face) in faces.iter().enumerate() {
            let sorted = key(face);
            if sorted[2] as usize >= points.len() || sorted[0] == sorted[1] || sorted[1] == sorted[2] {
                return Err(format!("invalid vertices in boundary facet {i}"));
            }
            if !unique_faces.insert(sorted) {
                return Err(format!("duplicate boundary facet {i}"));
            }
            let [a, b, c] = face.map(|j| points[j as usize]);
            let normal = (b - a).cross(c - a);
            if !normal.is_finite() || normal == Vec3::ZERO {
                return Err(format!("degenerate or numerically unresolved boundary facet {i}"));
            }
            for (k, (a, b)) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])]
                .into_iter()
                .enumerate()
            {
                stars[a as usize].push(i);
                let at = [a.min(b), a.max(b)];
                let (other, j, forward) = *edges.entry(at).or_insert((i, k, a < b));
                if other == i {
                    continue;
                }
                if forward == (a < b) || adjacent[other][j].is_some() {
                    return Err(format!(
                        "boundary edge {at:?} is nonmanifold or inconsistently wound"
                    ));
                }
                adjacent[other][j] = Some(i);
                adjacent[i][k] = Some(other);
            }
        }
        if adjacent.iter().flatten().any(Option::is_none) {
            return Err("open boundary: every edge must have two opposed facets".into());
        }
        // Two individually closed shells touching at a vertex still fail the
        // link test: each referenced vertex must have a single incident ring.
        for (v, star) in stars.iter().enumerate() {
            let Some(&seed) = star.first() else {
                return Err(format!("unused boundary point {v}"));
            };
            let mut from = None;
            let mut face = seed;
            for step in 0..star.len() {
                let i = faces[face].iter().position(|&x| x as usize == v).unwrap();
                let next = adjacent[face][i]
                    .filter(|j| Some(*j) != from)
                    .or(adjacent[face][(i + 2) % 3])
                    .unwrap();
                from = Some(face);
                face = next;
                if (face == seed) != (step + 1 == star.len()) {
                    return Err(format!("boundary vertex {v} has a disconnected incident ring"));
                }
            }
        }
        Ok(())
    }
}

fn super_tet(points: &[Vec3]) -> Result<[Vec3; 4], String> {
    let bounds = |at: usize| {
        points
            .iter()
            .map(|p| p[at])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    };
    let [(x0, x1), (y0, y1), (z0, z1)] = std::array::from_fn(bounds);
    let center = Vec3::new(x0 * 0.5 + x1 * 0.5, y0 * 0.5 + y1 * 0.5, z0 * 0.5 + z1 * 0.5);
    let r = points.iter().map(|p| (*p - center).abs_max()).fold(0., f64::max) * 16.;
    let vertices = [[1., 1., 1.], [1., -1., -1.], [-1., 1., -1.], [-1., -1., 1.]]
        .map(|[x, y, z]| center + Vec3::new(x * r, y * r, z * r));
    if r == 0. || vertices.iter().any(|p| !p.is_finite()) {
        return Err("cannot bound boundary coordinates for volume fill".into());
    }
    Ok(vertices)
}

fn delaunay(input: &[Vec3], work: &mut usize) -> Result<Vec<Tet>, String> {
    let n = input.len() as u32;
    let mut points = input.iter().copied().map(point).collect::<Vec<_>>();
    points.extend(super_tet(input)?.map(point));
    let mut seed = [n, n + 1, n + 2, n + 3];
    let [a, b, c, d] = seed.map(|i| points[i as usize]);
    let sign = orient3d(a, b, c, d);
    if sign == 0. {
        return Err("degenerate exterior bounding tetrahedron".into());
    }
    if sign < 0. {
        seed.swap(0, 1);
    }
    if points[..n as usize].iter().any(|&p| {
        tet_faces(seed)
            .into_iter()
            .any(|f| relative_orientation(&points, f, p) >= 0.)
    }) {
        return Err("boundary is outside the verified exterior tetrahedron".into());
    }
    let mut order: Vec<u32> = (0..n).collect();
    let mut rng = 0xaad6_6ac5_u32;
    for i in (1..order.len()).rev() {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        order.swap(i, rng as usize % (i + 1));
    }
    delaunay::triangulate(&points, seed, order, work)
}

#[derive(Clone, Copy)]
struct Side {
    tet: usize,
    face: Face,
}
type Incidence = BTreeMap<Face, (Side, Option<Side>)>;

fn incidence(cells: &[Tet]) -> Result<Incidence, String> {
    let mut map = BTreeMap::new();
    for (tet, &cell) in cells.iter().enumerate() {
        for face in tet_faces(cell) {
            let side = Side { tet, face };
            let (first, second) = map.entry(key(face)).or_insert((side, None));
            if first.tet == tet {
                continue;
            }
            if second.is_some() || !same_winding(first.face, opposite(face)) {
                return Err("tetrahedra have nonmanifold or inconsistently oriented internal faces".into());
            }
            *second = Some(side);
        }
    }
    Ok(map)
}

fn extract(
    input: &[Vec3],
    cells: Vec<Tet>,
    map: &Incidence,
    boundary: Vec<BoundaryFacet>,
) -> Result<VolumeFill, String> {
    let mut adjacency = vec![Vec::new(); cells.len()];
    let mut mark = vec![None; cells.len()];
    let mut queue = VecDeque::new();
    let n = input.len() as u32;
    let mut constrained = BTreeMap::new();
    for facet in &boundary {
        if constrained.insert(key(facet.nodes), facet.nodes).is_some() {
            return Err("duplicate recovered boundary facet".into());
        }
    }
    for (i, t) in cells.iter().enumerate() {
        if t.iter().any(|&v| v >= n) {
            mark[i] = Some(false);
            queue.push_back(i);
        }
    }
    for (face, (a, b)) in map {
        let crosses = constrained.contains_key(face);
        if let Some(b) = b {
            adjacency[a.tet].push((b.tet, crosses));
            adjacency[b.tet].push((a.tet, crosses));
        } else if crosses || mark[a.tet] != Some(false) {
            return Err("Delaunay complex has a hole outside its enclosing shell".into());
        }
    }
    while let Some(i) = queue.pop_front() {
        let inside = mark[i].unwrap();
        for &(next, crosses) in &adjacency[i] {
            let wanted = inside ^ crosses;
            match mark[next] {
                Some(have) if have != wanted => {
                    return Err("boundary does not separate consistent material regions".into());
                }
                Some(_) => (),
                None => {
                    mark[next] = Some(wanted);
                    queue.push_back(next);
                }
            }
        }
    }
    if mark.iter().any(Option::is_none) {
        return Err("Delaunay exterior flood did not reach every cell".into());
    }
    let mut seen = 0;
    for (face, (a, b)) in map {
        let first = mark[a.tet] == Some(true);
        let second = b.is_some_and(|b| mark[b.tet] == Some(true));
        let source = constrained.get(face);
        if first == second {
            if source.is_some() {
                return Err("a recovered facet has material on both sides or neither".into());
            }
        } else {
            let outward = if first { a.face } else { b.unwrap().face };
            if !source.is_some_and(|&s| same_winding(s, outward)) {
                return Err(
                    "volume boundary is missing or oppositely wound after material extraction".into(),
                );
            }
            seen += 1;
        }
    }
    if seen != boundary.len() {
        return Err("not every recovered facet belongs to the material boundary".into());
    }
    let cells = cells
        .into_iter()
        .zip(mark)
        .filter_map(|(t, m)| (m == Some(true)).then_some(t))
        .collect::<Vec<_>>();
    if cells.is_empty() {
        return Err("no interior material tetrahedra were certified".into());
    }
    Ok(VolumeFill {
        points: input.to_vec(),
        cells,
        boundary,
        added_boundary_vertices: Vec::new(),
    })
}

/// Fill a closed oriented triangulated boundary. Every input triangle must
/// be recovered exactly; no inferred bridges are permitted.
pub fn fill_boundary(points: &[Vec3], faces: &[Face]) -> Result<VolumeFill, String> {
    fill(points, faces, None, None)
}

/// Permit certifiably equivalent coplanar triangulations inside each supplied
/// owner patch. Levels of nesting are classified by exterior flood parity.
pub fn fill_labeled_boundary(points: &[Vec3], faces: &[Face], labels: &[u32]) -> Result<VolumeFill, String> {
    if faces.len() != labels.len() {
        return Err("each boundary facet requires one owner patch".into());
    }
    fill(points, faces, Some(labels), None)
}

/// CAD-specific recovery with a bounded rounding allowance for new vertices.
/// The caller must map recovery vertices to the owning exact CAD geometry and
/// certify the resulting cells before exposing a solver mesh.
pub fn fill_cad_boundary(
    points: &[Vec3],
    faces: &[Face],
    labels: &[u32],
    repair_tolerance_mm: f64,
) -> Result<VolumeFill, String> {
    if faces.len() != labels.len() {
        return Err("each boundary facet requires one owner patch".into());
    }
    if !repair_tolerance_mm.is_finite() || repair_tolerance_mm <= 0. {
        return Err("expected a finite positive CAD boundary recovery tolerance".into());
    }
    fill(points, faces, Some(labels), Some(repair_tolerance_mm))
}

/// Where a recovery vertex belongs, given the points so far (its own entry holds the chord
/// construction): the caller's exact CAD point, or None to keep the construction.
pub type Place<'a> = &'a mut dyn FnMut(&BoundaryVertex, &[Vec3]) -> Option<Vec3>;

/// [`fill_cad_boundary`], placing each recovery vertex where `place` says as it is inserted, so
/// the tetrahedra are built around its final position and nothing moves afterwards. A placement
/// that would fold one of the vertex's new boundary facets keeps the chord construction.
pub fn fill_cad_boundary_placed(
    points: &[Vec3],
    faces: &[Face],
    labels: &[u32],
    repair_tolerance_mm: f64,
    place: Place,
) -> Result<VolumeFill, String> {
    if faces.len() != labels.len() {
        return Err("each boundary facet requires one owner patch".into());
    }
    if !repair_tolerance_mm.is_finite() || repair_tolerance_mm <= 0. {
        return Err("expected a finite positive CAD boundary recovery tolerance".into());
    }
    fill_with(
        points,
        faces,
        Some(labels),
        Some(repair_tolerance_mm),
        Some(place),
    )
}

/// Move a new recovery vertex to `place`'s point when every boundary facet using it keeps the
/// winding it had at the construction.
fn placed(points: &mut [Vec3], faces: &[Face], vertex: &BoundaryVertex, place: &mut Option<Place>) {
    let Some(place) = place else { return };
    let n = vertex.node as usize;
    let Some(q) = place(vertex, points) else { return };
    let p = points[n];
    if !q.is_finite() || q == p || points.contains(&q) {
        return;
    }
    let corners = |face: Face, at: Vec3| face.map(|v| if v as usize == n { at } else { points[v as usize] });
    if faces
        .iter()
        .filter(|f| f.contains(&vertex.node))
        .all(|&f| segments::keeps_winding(corners(f, p), &[corners(f, q)]))
    {
        points[n] = q;
    }
}

fn fill(
    points: &[Vec3],
    faces: &[Face],
    labels: Option<&[u32]>,
    repair_tolerance_mm: Option<f64>,
) -> Result<VolumeFill, String> {
    fill_with(points, faces, labels, repair_tolerance_mm, None)
}

fn fill_with(
    points: &[Vec3],
    faces: &[Face],
    labels: Option<&[u32]>,
    repair_tolerance_mm: Option<f64>,
    mut place: Option<Place>,
) -> Result<VolumeFill, String> {
    Soup::check(points, faces)?;
    let Some(labels) = labels else {
        let cells = delaunay(points, &mut 0)?;
        let map = incidence(&cells)?;
        let boundary = faces
            .iter()
            .enumerate()
            .map(|(parent, &nodes)| BoundaryFacet { nodes, parent })
            .collect::<Vec<_>>();
        if let Some(facet) = boundary.iter().find(|f| !map.contains_key(&key(f.nodes))) {
            return Err(format!(
                "could not recover boundary facet {}; no volume was filled",
                facet.parent
            ));
        }
        return extract(points, cells, &map, boundary);
    };

    let mut points = points.to_vec();
    let mut faces = faces.to_vec();
    let mut owners = labels.to_vec();
    let mut parents = (0..faces.len()).collect::<Vec<_>>();
    let mut added = Vec::new();
    let mut work = 0;
    const ROUNDS: usize = 64;
    const ROUNDS_ONE_FACET: usize = 12;
    for round in 0..=ROUNDS {
        let mut cells = delaunay(&points, &mut work)?;
        let mut exterior = points.clone();
        exterior.extend(super_tet(&points)?);
        flips::restore(&exterior, &mut cells, &faces)?;
        let map = incidence(&cells)?;
        let available = map
            .keys()
            .copied()
            .filter(|f| (f[2] as usize) < points.len())
            .collect::<BTreeSet<_>>();
        let missing = faces.iter().position(|&face| !available.contains(&key(face)));
        let recovered = if missing.is_none() {
            Ok(faces
                .iter()
                .enumerate()
                .map(|(parent, &nodes)| BoundaryFacet { nodes, parent })
                .collect())
        } else {
            recover::recover(&points, &faces, &owners, &available)
        };
        let recovery_error = match recovered {
            Ok(mut boundary) => {
                for face in &mut boundary {
                    face.parent = parents[face.parent];
                }
                let mut fill = extract(&points, cells, &map, boundary)?;
                fill.added_boundary_vertices = added;
                return Ok(fill);
            }
            Err(error) => error,
        };
        let allowance = (MAX_BOUNDARY_POINTS - points.len()).min(16);
        if round == ROUNDS || allowance == 0 {
            return Err(format!("{recovery_error}; exhausted boundary recovery budget"));
        }
        let splits = segments::split_missing(
            &mut points,
            &mut faces,
            &mut owners,
            &mut parents,
            &available,
            allowance,
            repair_tolerance_mm.map(|t| t / ROUNDS as f64),
        )?;
        if !splits.is_empty() {
            for s in splits {
                let vertex = BoundaryVertex {
                    node: s.node,
                    source: BoundarySource::Edge {
                        edge: s.edge,
                        fraction: s.fraction,
                        parents: s.parents,
                    },
                };
                placed(&mut points, &faces, &vertex, &mut place);
                added.push(vertex);
            }
            continue;
        }
        let Some(first) = recovery_error.target_facet() else {
            return Err(recovery_error.to_string());
        };
        // One facet a round through the first ROUNDS_ONE_FACET rounds (every mesh that filled
        // before keeps its exact recovery); past them, one facet of every failing component.
        let targets = if round < ROUNDS_ONE_FACET {
            vec![first]
        } else {
            let mut t = recovery_error.target_facets();
            t.truncate(allowance);
            t
        };
        let tolerance = repair_tolerance_mm.map(|t| t / ROUNDS as f64);
        for i in targets {
            let facet = faces[i];
            let Some((position, weights)) = facet_point(&points, facet, tolerance) else {
                if i == first {
                    return Err(format!(
                        "{recovery_error}; no verified interior split for facet {}",
                        parents[i]
                    ));
                }
                continue;
            };
            let node = points.len() as u32;
            points.push(position);
            let [a, b, c] = facet;
            faces[i] = [a, b, node];
            faces.extend([[b, c, node], [c, a, node]]);
            let parent = parents[i];
            parents.extend([parent; 2]);
            owners.extend([owners[i]; 2]);
            let vertex = BoundaryVertex {
                node,
                source: BoundarySource::Facet {
                    facet,
                    weights,
                    parent,
                },
            };
            placed(&mut points, &faces, &vertex, &mut place);
            added.push(vertex);
        }
    }
    unreachable!("bounded recovery loop exits at its final round")
}

/// A new vertex strictly inside `facet`: exactly on its plane where binary64 allows, else (a CAD
/// fill, given a per-round `tolerance`) the exact barycentric point rounded within that distance,
/// with all three children keeping the parent's winding. A curved patch's facet is seldom
/// exactly representable inside; the recorded weights let the caller place it on the CAD surface.
fn facet_point(points: &[Vec3], facet: Face, tolerance: Option<f64>) -> Option<(Vec3, [f64; 3])> {
    let [a, b, c] = facet.map(|v| points[v as usize]);
    let cross = (b - a).cross(c - a);
    let axis = [cross.x.abs(), cross.y.abs(), cross.z.abs()];
    let axis = (0..3).max_by(|&a, &b| axis[a].total_cmp(&axis[b]))?;
    let p2 = |v: Vec3| match axis {
        0 => Point2::new(v.y, v.z),
        1 => Point2::new(v.z, v.x),
        _ => Point2::new(v.x, v.y),
    };
    let sign = orient2d(p2(a), p2(b), p2(c));
    if sign == 0. {
        return None;
    }
    for weights in [[0.5, 0.25, 0.25], [0.25, 0.5, 0.25], [0.25, 0.25, 0.5]] {
        let p = a * weights[0] + b * weights[1] + c * weights[2];
        if p.is_finite()
            && orient3d(point(a), point(b), point(c), point(p)) == 0.
            && [(a, b), (b, c), (c, a)].iter().all(|&(u, v)| {
                let s = orient2d(p2(u), p2(v), p2(p));
                s != 0. && s.is_sign_positive() == sign.is_sign_positive()
            })
            && !points.contains(&p)
        {
            return Some((p, weights));
        }
    }
    let tolerance = tolerance?;
    let dy = |v: Vec3, axis: usize| Dy::from_f64(v[axis]);
    for weights in [
        [1. / 3., 1. / 3., 1. / 3.],
        [0.5, 0.25, 0.25],
        [0.25, 0.5, 0.25],
        [0.25, 0.25, 0.5],
    ] {
        // the weights as exact dyadics summing to one: the third is one minus the others
        let w0 = Dy::from_f64(weights[0]);
        let w1 = Dy::from_f64(weights[1]);
        let w2 = Dy::from_f64(1.).sub(&w0).sub(&w1);
        let target = std::array::from_fn(|axis| {
            dy(a, axis)
                .mul(&w0)
                .add(&dy(b, axis).mul(&w1))
                .add(&dy(c, axis).mul(&w2))
        });
        let Some(p) = segments::round_construction(target, tolerance) else {
            continue;
        };
        if !points.contains(&p) && segments::keeps_winding([a, b, c], &[[a, b, p], [b, c, p], [c, a, p]]) {
            return Some((p, weights));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tet_at(origin: Vec3, scale: f64) -> [Vec3; 4] {
        [
            origin,
            origin + Vec3::X * scale,
            origin + Vec3::Y * scale,
            origin + Vec3::Z * scale,
        ]
    }

    fn volume(fill: &VolumeFill) -> f64 {
        fill.cells
            .iter()
            .map(|c| {
                let [a, b, c, d] = c.map(|v| fill.points[v as usize]);
                let det = (b - a).dot((c - a).cross(d - a));
                assert!(det > 0.);
                det / 6.
            })
            .sum()
    }

    #[test]
    fn tetrahedron_recovers_orientation_and_input_ids() {
        let points = tet_at(Vec3::new(14., -7., 2.), 2.);
        let faces = tet_faces([0, 1, 2, 3]);
        let fill = fill_boundary(&points, &faces).unwrap();
        assert_eq!(fill.points, points);
        assert_eq!(fill.cells.len(), 1);
        assert_eq!(fill.boundary.iter().map(|f| f.nodes).collect::<Vec<_>>(), faces);
        assert_eq!(volume(&fill), 8. / 6.);
        let inward = faces.map(opposite);
        assert!(
            fill_boundary(&points, &inward)
                .unwrap_err()
                .contains("oppositely wound")
        );
    }

    #[test]
    fn flood_excludes_closed_void_without_a_ray_or_a_centroid_heuristic() {
        let mut points = tet_at(Vec3::ZERO, 12.).to_vec();
        points.extend(tet_at(Vec3::new(2., 2., 2.), 1.));
        let mut faces = tet_faces([0, 1, 2, 3]).to_vec();
        faces.extend(tet_faces([4, 5, 6, 7]).map(opposite));
        let fill = fill_boundary(&points, &faces).unwrap();
        assert!((volume(&fill) - (12. * 12. * 12. - 1.) / 6.).abs() < 1e-12);
        assert_eq!(fill.boundary.iter().map(|f| f.nodes).collect::<Vec<_>>(), faces);
        assert!(!fill.cells.iter().any(|cell| cell.iter().all(|&node| node >= 4)));
    }

    #[test]
    fn a_curved_patch_facet_splits_within_the_cad_rounding_budget() {
        // a vertical facet from the turned hub's relief cylinder: no exactly coplanar interior
        // point at the fixed weights, so only a CAD fill (with its budget) may split it
        let points = [
            Vec3::new(6.725197956322152, 13.965017452487494, -25.),
            Vec3::new(9.66409192881037, 12.11838797825446, -22.),
            Vec3::new(6.725197956322152, 13.965017452487494, -22.),
        ];
        assert!(facet_point(&points, [0, 1, 2], None).is_none());
        let (p, weights) = facet_point(&points, [0, 1, 2], Some(1e-9)).unwrap();
        let [a, b, c] = points;
        let exact = a * weights[0] + b * weights[1] + c * weights[2];
        assert!((p - exact).length() < 1e-9, "{p:?} vs {exact:?}");
        assert!(segments::keeps_winding(
            [a, b, c],
            &[[a, b, p], [b, c, p], [c, a, p]]
        ));
        assert!(facet_point(&points, [0, 1, 2], Some(1e-30)).is_none());
    }

    #[test]
    fn rejects_open_duplicate_and_nonmanifold_input() {
        let p = tet_at(Vec3::ZERO, 1.);
        let f = tet_faces([0, 1, 2, 3]);
        assert!(fill_boundary(&p, &f[..3]).is_err());
        let mut more = f.to_vec();
        more.push(f[0]);
        assert!(fill_boundary(&p, &more).unwrap_err().contains("duplicate"));
        let mut points = p.to_vec();
        points.extend([-Vec3::X, -Vec3::Y, -Vec3::Z]);
        let mut faces = f.to_vec();
        faces.extend(tet_faces([0, 5, 4, 6]));
        assert!(
            fill_boundary(&points, &faces)
                .unwrap_err()
                .contains("incident ring")
        );
    }
}

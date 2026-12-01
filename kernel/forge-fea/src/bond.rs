//! A conforming bond between two complete, coincident planar Tri6 patches.
use super::{EDGES, Mesh, TetFace, Vec3, inspect_tets};
use forge_math::Frame;
use std::collections::{BTreeMap, BTreeSet};

pub struct BondedPair {
    pub mesh: Mesh,
    pub shared_nodes: usize,
    pub shared_faces: usize,
}

fn coord_key(p: Vec3) -> [u64; 3] {
    [p.x, p.y, p.z].map(|v| if v == 0. { 0 } else { v.to_bits() })
}
fn face_key(f: [usize; 6]) -> [usize; 3] {
    let mut corners = [f[0], f[1], f[2]];
    corners.sort_unstable();
    corners
}
fn posed(mesh: &Mesh, pose: Frame) -> Result<Vec<Vec3>, String> {
    let points: Vec<_> = mesh
        .points
        .iter()
        .map(|p| pose.origin.to_vec() + pose.vec_to_world(*p))
        .collect();
    // Translation to a distant assembly origin must preserve the shape that was
    // certified in local coordinates, including both halves of each curved edge.
    for cell in &mesh.cells {
        for (k, (a, b)) in EDGES.into_iter().enumerate() {
            for (u, v) in [(cell[a], cell[4 + k]), (cell[4 + k], cell[b])] {
                let expected = pose.vec_to_world(mesh.points[v] - mesh.points[u]);
                let error = (points[v] - points[u] - expected).abs_max();
                if !error.is_finite() || error > 1e-10 * expected.abs_max() {
                    return Err("assembly coordinates lose precision on a solid bond element".into());
                }
            }
        }
    }
    Ok(points)
}

// The ten quadratic Bernstein control points bound the entire curved tetrahedron by
// their convex hull. Looking only at the ten Lagrange nodes can miss an overshoot.
fn check_half_space(
    mesh: &Mesh,
    points: &[Vec3],
    origin: Vec3,
    outside: Vec3,
    tolerance: f64,
) -> Result<(), String> {
    for cell in &mesh.cells {
        let d = cell.map(|i| (points[i] - origin).dot(outside));
        let over = |v: f64| !v.is_finite() || v > tolerance;
        if d[..4].iter().copied().any(over)
            || EDGES
                .iter()
                .enumerate()
                .any(|(i, &(a, b))| over(2. * d[4 + i] - 0.5 * (d[a] + d[b])))
        {
            return Err("solid extends across the requested bond plane".into());
        }
    }
    Ok(())
}

/// Share nodes on left.loaded and right.fixed in assembly coordinates, retain only
/// left.fixed and right.loaded as external sets. Both patches must already match
/// at every corner and mid-edge node, including face diagonals and orientation.
pub fn bonded_pair(
    left: &Mesh,
    left_pose: Frame,
    right: &Mesh,
    right_pose: Frame,
) -> Result<BondedPair, String> {
    let first = inspect_tets(left)?;
    let second = inspect_tets(right)?;
    let left_keys: BTreeSet<_> = left.loaded.iter().map(|&f| face_key(f)).collect();
    let right_nodes: BTreeSet<_> = right.fixed.iter().copied().collect();
    let left_faces: Vec<_> = first
        .boundary
        .iter()
        .filter(|f| left_keys.contains(&face_key(f.nodes)))
        .collect();
    let right_faces: Vec<_> = second
        .boundary
        .iter()
        .filter(|f| f.nodes.iter().all(|i| right_nodes.contains(i)))
        .collect();
    if left_faces.is_empty() || left_faces.len() != right_faces.len() {
        return Err("bond requires matching complete Tri6 face patches".into());
    }
    let nodes = |faces: &[&TetFace]| faces.iter().flat_map(|f| f.nodes).collect::<BTreeSet<usize>>();
    let shared = nodes(&left_faces);
    if shared.len() != right_nodes.len() || nodes(&right_faces) != right_nodes {
        return Err("incomplete solid bond node set".into());
    }
    let mut points = posed(left, left_pose)?;
    let moving = posed(right, right_pose)?;
    let mut coordinates = BTreeMap::new();
    for &id in &shared {
        if coordinates.insert(coord_key(points[id]), id).is_some() {
            return Err("coincident duplicate node in solid bond".into());
        }
    }
    let mut seen = BTreeSet::new();
    let mut map = Vec::with_capacity(moving.len());
    for (id, &p) in moving.iter().enumerate() {
        if right_nodes.contains(&id) {
            let &target = coordinates
                .get(&coord_key(p))
                .ok_or("solid bond nodes do not coincide in assembly coordinates")?;
            let relative = (right_pose.origin - left_pose.origin) + right_pose.vec_to_world(right.points[id]);
            if relative != left_pose.vec_to_world(left.points[target]) {
                return Err("solid bond nodes do not coincide in a common local frame".into());
            }
            if !seen.insert(target) {
                return Err("ambiguous solid bond node".into());
            }
            map.push(target);
        } else {
            map.push(points.len());
            points.push(p);
        }
    }

    let tri = left_faces[0].nodes;
    let origin = points[tri[0]];
    let normal = (points[tri[1]] - origin)
        .cross(points[tri[2]] - origin)
        .normalize()
        .ok_or("degenerate bond plane")?
        .get();
    let scale = points.iter().map(|p| (*p - origin).length()).fold(0., f64::max);
    let tol = 128. * f64::EPSILON * scale;
    if shared
        .iter()
        .any(|&i| (points[i] - origin).dot(normal).abs() > tol)
    {
        return Err("solid bond patch must be planar".into());
    }
    check_half_space(left, &points, origin, normal, tol)?;
    check_half_space(right, &moving, origin, -normal, tol)?;
    let external_loaded = right.loaded.iter().map(|f| f.map(|n| map[n])).collect();
    let mut cells = left.cells.clone();
    cells.extend(right.cells.iter().map(|c| c.map(|i| map[i])));
    let mesh = Mesh {
        points,
        cells,
        fixed: left.fixed.clone(),
        loaded: external_loaded,
    };
    // Full quadratic matching, opposite orientations and expected disappearance of
    // both patch skins. Corner-only matches must never leave a free internal face.
    let joined = inspect_tets(&mesh)?;
    if joined.boundary.len() != first.boundary.len() + second.boundary.len() - 2 * left_faces.len()
        || joined
            .boundary
            .iter()
            .any(|f| left_keys.contains(&face_key(f.nodes)))
    {
        return Err("solid bond triangulations differ across the interface".into());
    }
    Ok(BondedPair {
        mesh,
        shared_nodes: shared.len(),
        shared_faces: left_faces.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::Point3;

    fn cube() -> Mesh {
        let mut points: Vec<_> = (0..8)
            .map(|i| Vec3::new((i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64))
            .collect();
        let mut cells = Vec::new();
        let mut mids = BTreeMap::new();
        // Six tetrahedra around the same body diagonal. The opposite square
        // faces have matching diagonals under translation along any cube axis.
        for (a, b) in [(1, 2), (2, 1), (4, 2), (2, 4), (4, 1), (1, 4)] {
            let mut tet = [0, a, a | b, 7];
            if (points[tet[1]] - points[0])
                .cross(points[tet[2]] - points[0])
                .dot(points[7] - points[0])
                < 0.
            {
                tet.swap(1, 2);
            }
            let mut c = [0; 10];
            c[..4].copy_from_slice(&tet);
            for (k, (i, j)) in EDGES.into_iter().enumerate() {
                let (x, y) = (tet[i], tet[j]);
                c[4 + k] = *mids.entry((x.min(y), x.max(y))).or_insert_with(|| {
                    points.push((points[x] + points[y]) * 0.5);
                    points.len() - 1
                });
            }
            cells.push(c);
        }
        let mut mesh = Mesh {
            points,
            cells,
            fixed: vec![],
            loaded: vec![],
        };
        let boundary = inspect_tets(&mesh).unwrap().boundary;
        mesh.fixed = (0..mesh.points.len())
            .filter(|&i| mesh.points[i].x == 0.)
            .collect();
        mesh.loaded = boundary
            .into_iter()
            .filter(|f| f.nodes.iter().all(|&i| mesh.points[i].x == 1.))
            .map(|f| f.nodes)
            .collect();
        mesh
    }

    #[test]
    fn placement_roundoff_cannot_close_a_gap_or_hide_an_overlap() {
        let mut block = cube();
        for p in &mut block.points {
            p.x *= 9.25;
        }
        let mut left = Frame::WORLD;
        left.origin.x = (1_u64 << 52) as f64;
        for separation in [9., 10.] {
            let mut right = left;
            right.origin.x += separation;
            assert!(bonded_pair(&block, left, &block, right).is_err());
        }
    }

    #[test]
    fn verified_bond_transfers_force_and_preserves_the_linear_solution() {
        let block = cube();
        let mut pose = Frame::WORLD;
        pose.origin = Point3::new(1., 0., 0.);
        let bonded = bonded_pair(&block, Frame::WORLD, &block, pose).unwrap();
        assert_eq!((bonded.shared_nodes, bonded.shared_faces), (9, 2));
        let field = crate::solve(&bonded.mesh, 2000., 0., Vec3::new(10., 0., 0.)).unwrap();
        assert!((field.volume - 2.).abs() < 1e-12);
        assert!((field.reaction + Vec3::X * 10.).length() < 1e-9);
        for (x, u) in bonded.mesh.points.iter().zip(&field.u) {
            assert!((*u - Vec3::X * (0.005 * x.x)).length() < 1e-13);
        }
        pose.origin.x += 1e-12;
        assert!(bonded_pair(&block, Frame::WORLD, &block, pose).is_err());
    }
}

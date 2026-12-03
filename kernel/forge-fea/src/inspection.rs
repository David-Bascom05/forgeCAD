//! Geometry-only inspection and subdivision of the same quadratic cells used by the solver.
use super::{EDGES, Mesh, Vec3, certified_jacobians, det, jacobian, offsets, pressure_face, rules};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct TetQuality {
    /// Corner-tetrahedron mean ratio (one for a regular tetrahedron).
    pub mean_ratio: f64,
    /// Minimum scaled Jacobian over the four corner samples and incident-edge bases.
    /// The separate Bernstein test certifies positivity throughout the curved cell.
    pub min_scaled_jacobian: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct TetFace {
    pub cell: usize,
    /// Outward orientation. Corners, then midpoints of edges 01, 12, 20.
    pub nodes: [usize; 6],
}

#[derive(Debug)]
pub struct TetInspection {
    pub cells: Vec<TetQuality>,
    pub boundary: Vec<TetFace>,
    pub worst_cell: usize,
    pub volume: f64,
    pub loaded_area: f64,
    /// Direction-independent force facets may use either winding. Pressure requires zero.
    pub reversed_load_faces: usize,
}

const FACES: [[usize; 6]; 4] = [
    [1, 2, 3, 5, 9, 8],
    [0, 3, 2, 7, 9, 6],
    [0, 1, 3, 4, 8, 7],
    [0, 2, 1, 6, 5, 4],
];

/// Outward Tri6 faces of a positively oriented VTK quadratic tetrahedron.
pub fn cell_faces(cell: [usize; 10]) -> [[usize; 6]; 4] {
    FACES.map(|face| face.map(|i| cell[i]))
}

// Rotate, preserving orientation and edge association, until the smallest corner is first.
fn rotate(face: [usize; 6]) -> [usize; 6] {
    let first = if face[0] < face[1] && face[0] < face[2] {
        0
    } else if face[1] < face[2] {
        1
    } else {
        2
    };
    std::array::from_fn(|i| 3 * (i / 3) + (i % 3 + first) % 3).map(|i| face[i])
}

fn reverse([a, b, c, ab, bc, ca]: [usize; 6]) -> [usize; 6] {
    [a, c, b, ca, bc, ab]
}

fn corners([a, b, c, ..]: [usize; 6]) -> [usize; 3] {
    let mut key = [a, b, c];
    key.sort_unstable();
    key
}

fn scaled([a, b, c]: [Vec3; 3]) -> f64 {
    let [ab, ac, ad, bc, bd, cd] = [a, b, c, b - a, c - a, c - b].map(|e| e.length());
    let norm = (ab * ac * ad)
        .max(ab * bc * bd)
        .max(ac * bc * cd)
        .max(ad * bd * cd);
    det(a, b, c) / norm
}

pub fn inspect_tets(mesh: &Mesh) -> Result<TetInspection, String> {
    if mesh.cells.is_empty() {
        return Err("empty tetrahedral mesh".into());
    }
    let mut cells = Vec::<TetQuality>::with_capacity(mesh.cells.len());
    let mut faces = Vec::with_capacity(mesh.cells.len() * 4);
    let mut worst_cell = 0;
    let mut volume = 0.;
    let corner_rule = rules(0., 1.);
    for (id, nodes) in mesh.cells.iter().enumerate() {
        let mut sorted = *nodes;
        sorted.sort_unstable();
        if sorted[9] >= mesh.points.len() || sorted.windows(2).any(|p| p[0] == p[1]) {
            return Err(format!("Tet10 {} references missing or repeated nodes", id + 1));
        }
        let x = offsets(&nodes.map(|i| mesh.points[i]));
        let j = corner_rule.each_ref().map(|d| jacobian(&x, d));
        let vol = certified_jacobians(j)
            .ok_or_else(|| format!("Tet10 {} has uncertified or inverted geometry", id + 1))?;
        let chord = det(x[1], x[2], x[3]);
        if !chord.is_finite() || chord <= 0. {
            return Err(format!(
                "Tet10 {} has inverted or degenerate corner geometry",
                id + 1
            ));
        }
        let length = forge_math::dmath::cbrt(chord * 0.5);
        let sum = EDGES.iter().map(|&(a, b)| (x[b] - x[a]).length_sq()).sum::<f64>();
        let mean_ratio = (12. * length * length / sum).min(1.);
        let quality = TetQuality {
            mean_ratio,
            min_scaled_jacobian: j.map(scaled).into_iter().fold(1., f64::min),
        };
        if id == 0 || mean_ratio < cells[worst_cell].mean_ratio {
            worst_cell = id;
        }
        cells.push(quality);
        volume += vol;
        for face in cell_faces(*nodes) {
            let nodes = rotate(face);
            faces.push((corners(nodes), TetFace { cell: id, nodes }));
        }
    }
    if !volume.is_finite() {
        return Err("non-finite mesh volume".into());
    }
    faces.sort_unstable_by_key(|(key, _)| *key);
    let mut boundary = Vec::new();
    for group in faces.chunk_by(|a, b| a.0 == b.0) {
        match group {
            [(_, face)] => boundary.push(*face),
            [(_, a), (_, b)] if reverse(a.nodes) == b.nodes => (),
            _ => {
                return Err(format!(
                    "nonconforming or nonmanifold tetrahedral face {:?}",
                    group[0].0
                ));
            }
        }
    }
    let mut reversed_load_faces = 0;
    let mut loaded_area = 0.;
    let mut loaded = std::collections::BTreeSet::new();
    for &face in &mesh.loaded {
        let face = rotate(face);
        let key = corners(face);
        let index = boundary
            .binary_search_by_key(&key, |f| corners(f.nodes))
            .map_err(|_| format!("loaded triangle {key:?} is not on the volume boundary"))?;
        let outer = boundary[index].nodes;
        if (face != outer && reverse(face) != outer) || !loaded.insert(key) {
            return Err(format!("invalid or duplicate loaded face {key:?}"));
        }
        reversed_load_faces += usize::from(face != outer);
        loaded_area += pressure_face(face.map(|i| mesh.points[i]), 1.).0;
    }
    Ok(TetInspection {
        cells,
        boundary,
        worst_cell,
        volume,
        loaded_area,
        reversed_load_faces,
    })
}

/// Restrict the parent quadratic mapping to four subtetrahedra meeting at its reference
/// centroid. Every external Tri6 and all existing nodes keep their geometry and IDs.
pub fn split_tet(mesh: &mut Mesh, cell: usize) -> Result<(), String> {
    let parent = *mesh.cells.get(cell).ok_or("unknown Tet10 for split")?;
    if parent.iter().any(|&v| v >= mesh.points.len()) {
        return Err("invalid split parent".into());
    }
    let x = parent.map(|i| mesh.points[i]);
    let delta = offsets(&x);
    let at = |l: [f64; 4]| {
        let mut p = Vec3::ZERO;
        for i in 1..4 {
            p += delta[i] * (l[i] * (2. * l[i] - 1.));
        }
        for (i, (a, b)) in EDGES.into_iter().enumerate() {
            p += delta[4 + i] * (4. * l[a] * l[b]);
        }
        x[0] + p
    };
    let origin = mesh.points.len();
    let new_points: [Vec3; 5] = std::array::from_fn(|i| {
        if i == 0 {
            at([0.25; 4])
        } else {
            let mut l = [0.125; 4];
            l[i - 1] += 0.5;
            at(l)
        }
    });
    let mut mids = BTreeMap::new();
    for (i, (a, b)) in EDGES.into_iter().enumerate() {
        mids.insert((a.min(b), a.max(b)), parent[4 + i]);
    }
    for i in 0..4 {
        mids.insert((i, 4), origin + 1 + i);
    }
    let corner_rule = rules(0., 1.);
    let mut children = [[0; 10]; 4];
    for (i, child) in children.iter_mut().enumerate() {
        let mut local = [0, 1, 2, 3];
        local[i] = 4;
        for k in 0..4 {
            child[k] = if local[k] == 4 { origin } else { parent[local[k]] };
        }
        for (k, (a, b)) in EDGES.into_iter().enumerate() {
            let (a, b) = (local[a], local[b]);
            child[4 + k] = mids[&(a.min(b), a.max(b))];
        }
        let dx = offsets(&child.map(|id| {
            if id < origin {
                mesh.points[id]
            } else {
                new_points[id - origin]
            }
        }));
        if super::certified_volume(&dx, &corner_rule).is_none() || det(dx[1], dx[2], dx[3]) <= 0. {
            return Err("subdivision would create an uncertified Tet10".into());
        }
    }
    mesh.points.extend(new_points);
    mesh.cells[cell] = children[0];
    mesh.cells.extend_from_slice(&children[1..]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_tet() -> Mesh {
        let mut points = vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        for (a, b) in EDGES {
            points.push((points[a] + points[b]) * 0.5);
        }
        Mesh {
            points,
            cells: vec![std::array::from_fn(|i| i)],
            fixed: vec![0, 1, 2, 4, 5, 6],
            loaded: vec![FACES[0]],
        }
    }

    #[test]
    fn subdivision_restricts_a_curved_cell_and_keeps_all_six_nodes_of_every_face() {
        let mut mesh = unit_tet();
        mesh.points[5] += Vec3::new(0.05, 0.04, 0.);
        let before = inspect_tets(&mesh).unwrap();
        let tri6 = |geometry: &TetInspection| geometry.boundary.iter().map(|f| f.nodes).collect::<Vec<_>>();
        let old_points = mesh.points.clone();
        let controls = (mesh.fixed.clone(), mesh.loaded.clone());
        split_tet(&mut mesh, 0).unwrap();
        let after = inspect_tets(&mesh).unwrap();
        assert_eq!(mesh.cells.len(), 4);
        assert_eq!(mesh.points.len(), 15);
        assert_eq!(old_points, mesh.points[..10]);
        assert_eq!(controls, (mesh.fixed.clone(), mesh.loaded.clone()));
        assert_eq!(tri6(&before), tri6(&after));
        assert!((before.volume - after.volume).abs() < 2e-15);
        assert_eq!(before.loaded_area, after.loaded_area);
        // Compare against the original map at a generic interior location in every child.
        let map = |vertices: [Vec3; 10], l: [f64; 4]| {
            let mut x = Vec3::ZERO;
            for a in 0..4 {
                x += vertices[a] * (l[a] * (2. * l[a] - 1.));
            }
            for (i, (a, b)) in EDGES.into_iter().enumerate() {
                x += vertices[4 + i] * (4. * l[a] * l[b]);
            }
            x
        };
        for (i, child) in mesh.cells.iter().enumerate() {
            let l = [0.13, 0.24, 0.56, 0.07];
            let parent_l = std::array::from_fn(|a| if a == i { 0.25 * l[i] } else { l[a] + 0.25 * l[i] });
            let parent = map(std::array::from_fn(|i| old_points[i]), parent_l);
            let actual = map(child.map(|v| mesh.points[v]), l);
            assert!((parent - actual).length() < 1e-14);
        }
    }

    #[test]
    fn rejects_duplicate_nonconforming_and_inverted_cells_and_identifies_inward_loads() {
        let mut mesh = unit_tet();
        mesh.loaded[0] = reverse(mesh.loaded[0]);
        assert_eq!(inspect_tets(&mesh).unwrap().reversed_load_faces, 1);
        mesh.cells.push(mesh.cells[0]);
        assert!(inspect_tets(&mesh).is_err());
        mesh.cells.pop();
        split_tet(&mut mesh, 0).unwrap();
        let old_mid = mesh.cells[0][4];
        mesh.points.push(mesh.points[old_mid]);
        mesh.cells[0][4] = mesh.points.len() - 1;
        assert!(inspect_tets(&mesh).is_err());
        let mut mesh = unit_tet();
        mesh.points[4] = Vec3::new(-0.25, 0., 0.);
        assert!(inspect_tets(&mesh).is_err());
        assert!(split_tet(&mut mesh, 0).is_err());
        assert_eq!(mesh.cells.len(), 1);
        assert_eq!(mesh.points.len(), 10);
    }
}

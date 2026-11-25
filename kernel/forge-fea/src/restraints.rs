//! Check that the prescribed components remove the six infinitesimal rigid motions
//! of each connected piece before attempting Cholesky on its stiffness matrix.
use crate::Mesh;
use forge_math::Vec3;
use std::collections::BTreeMap;

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while i != parent[i] {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn add(basis: &mut Vec<[f64; 6]>, mut row: [f64; 6]) {
    // Reorthogonalize before testing independence. Row coefficients are
    // dimensionless, with rotations scaled by the size of this piece.
    for _ in 0..2 {
        for b in basis.iter() {
            let d = row.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
            for (x, y) in row.iter_mut().zip(b) {
                *x -= d * y;
            }
        }
    }
    let len = row.iter().map(|v| v * v).sum::<f64>().sqrt();
    if len > 1e-10 {
        basis.push(row.map(|x| x / len));
    }
}

pub(super) fn check(mesh: &Mesh, free: &[u8], tied_z: &[usize]) -> Result<(), String> {
    let mut parent = (0..mesh.points.len()).collect::<Vec<_>>();
    for cell in &mesh.cells {
        let first = root(&mut parent, cell[0]);
        for &i in &cell[1..] {
            let r = root(&mut parent, i);
            parent[r] = first;
        }
    }
    let mut pieces = BTreeMap::<usize, Vec<usize>>::new();
    for i in 0..mesh.points.len() {
        pieces.entry(root(&mut parent, i)).or_default().push(i);
    }
    let group = tied_z.first().map(|&i| root(&mut parent, i));
    if tied_z.iter().any(|&i| Some(root(&mut parent, i)) != group) {
        return Err("coupled_z must select nodes of one connected component".into());
    }
    for (&component, nodes) in &pieces {
        let origin = mesh.points[nodes[0]];
        let span = nodes
            .iter()
            .map(|&i| (mesh.points[i] - origin).length())
            .fold(0., f64::max);
        if !span.is_finite() || span == 0. {
            return Err(format!("orphan or degenerate component at node {}", nodes[0]));
        }
        let mut basis = Vec::<[f64; 6]>::with_capacity(6);
        for &i in nodes {
            let r = (mesh.points[i] - origin) / span;
            for (j, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
                if free[i] & (1 << j) != 0 {
                    continue;
                }
                let rot = r.cross(axis);
                let row = [axis.x, axis.y, axis.z, rot.x, rot.y, rot.z];
                add(&mut basis, row);
                if basis.len() == 6 {
                    break;
                }
            }
            if basis.len() == 6 {
                break;
            }
        }
        if basis.len() < 6 && Some(component) == group {
            // u_z(i) - u_z(j) = 0 cancels translation and constrains relative tilt.
            let reference = mesh.points[tied_z[0]];
            for &i in &tied_z[1..] {
                let rot = ((mesh.points[i] - reference) / span).cross(Vec3::Z);
                add(&mut basis, [0., 0., 0., rot.x, rot.y, rot.z]);
                if basis.len() == 6 {
                    break;
                }
            }
        }
        if basis.len() < 6 {
            return Err(format!(
                "under-restrained component at node {}: {} independent rigid motions remain within rank tolerance",
                nodes[0],
                6 - basis.len()
            ));
        }
    }
    Ok(())
}

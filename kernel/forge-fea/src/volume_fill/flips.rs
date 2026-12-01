//! Exact local recovery of a boundary segment between opposing tetrahedra.
//! The move removes only the shared face, and never removes a constrained face.
use super::{Face, Tet, incidence, key, point};
use forge_math::{Vec3, predicates::orient3d};
use std::collections::{BTreeMap, BTreeSet};

fn edges([a, b, c]: Face) -> [[u32; 2]; 3] {
    [[a, b], [b, c], [a, c]].map(|[i, j]| [i.min(j), i.max(j)])
}

fn replacement(points: &[Vec3], [i, j]: [u32; 2], [a, b, c]: Face) -> Option<[Tet; 3]> {
    let mut tets = [[i, j, a, b], [i, j, b, c], [i, j, c, a]];
    let signs = tets.map(|tet| {
        let [x, y, z, w] = tet.map(|v| point(points[v as usize]));
        orient3d(x, y, z, w)
    });
    // The two opposite vertices lie on opposite sides of the shared face
    // already. Equal nonzero signs certify that their segment intersects
    // its strict interior, so the replacement has exactly the same union.
    if signs
        .iter()
        .any(|&s| s == 0. || s.is_sign_positive() != signs[0].is_sign_positive())
    {
        return None;
    }
    if signs[0] < 0. {
        for tet in &mut tets {
            tet.swap(0, 1);
        }
    }
    Some(tets)
}

fn face_moves(
    points: &[Vec3],
    cells: &[Tet],
    wanted: &BTreeSet<Face>,
    protected: &BTreeSet<Face>,
    protected_edges: &BTreeSet<[u32; 2]>,
    removed: &mut [bool],
    added: &mut Vec<Tet>,
) {
    let mut stars = BTreeMap::<[u32; 2], Vec<usize>>::new();
    for (i, &[a, b, c, d]) in cells.iter().enumerate() {
        for [u, v] in [[a, b], [a, c], [a, d], [b, c], [b, d], [c, d]] {
            let edge = [u.min(v), u.max(v)];
            if !protected_edges.contains(&edge) {
                stars.entry(edge).or_default().push(i);
            }
        }
    }
    for (edge, star) in stars {
        let [i, j, k] = star[..] else { continue };
        if removed[i] || removed[j] || removed[k] {
            continue;
        }
        let ring = star
            .iter()
            .flat_map(|&id| cells[id])
            .filter(|v| !edge.contains(v))
            .collect::<BTreeSet<_>>();
        let [a, b, c] = ring.into_iter().collect::<Vec<_>>()[..] else {
            continue;
        };
        let [u, v] = edge;
        let face = [a, b, c];
        if !wanted.contains(&face)
            || face.iter().any(|&w| protected.contains(&key([u, v, w])))
            || replacement(points, edge, face).is_none()
        {
            continue;
        }
        let mut sides = [[a, b, c, u], [a, b, c, v]];
        let orient = |tet: Tet| {
            let [x, y, z, w] = tet.map(|id| point(points[id as usize]));
            orient3d(x, y, z, w)
        };
        let signs = sides.map(orient);
        if signs[0] == 0. || signs[1] == 0. || signs[0].is_sign_positive() == signs[1].is_sign_positive() {
            continue;
        }
        for (tet, sign) in sides.iter_mut().zip(signs) {
            if sign < 0. {
                tet.swap(0, 1);
            }
        }
        removed[i] = true;
        removed[j] = true;
        removed[k] = true;
        added.extend(sides);
    }
}

pub(super) fn restore(points: &[Vec3], cells: &mut Vec<Tet>, facets: &[Face]) -> Result<(), String> {
    let protected = facets.iter().copied().map(key).collect::<BTreeSet<_>>();
    let protected_edges = facets.iter().copied().flat_map(edges).collect::<BTreeSet<_>>();
    let mut wanted = protected_edges.clone();
    for _ in 0..16 {
        let map = incidence(cells)?;
        for edge in map.keys().copied().flat_map(edges) {
            wanted.remove(&edge);
        }
        let wanted_faces = protected
            .iter()
            .filter(|f| !map.contains_key(*f))
            .copied()
            .collect::<BTreeSet<_>>();
        if wanted.is_empty() && wanted_faces.is_empty() {
            return Ok(());
        }
        let mut removed = vec![false; cells.len()];
        let mut added = Vec::new();
        for (&face, &(a, b)) in &map {
            let Some(b) = b else { continue };
            if protected.contains(&face) || removed[a.tet] || removed[b.tet] {
                continue;
            }
            let opposite = |tet: Tet| tet.into_iter().find(|v| !face.contains(v)).unwrap();
            let i = opposite(cells[a.tet]);
            let j = opposite(cells[b.tet]);
            let edge = [i.min(j), i.max(j)];
            if !wanted.contains(&edge) {
                continue;
            }
            let Some(tets) = replacement(points, [i, j], a.face) else {
                continue;
            };
            removed[a.tet] = true;
            removed[b.tet] = true;
            added.extend(tets);
            wanted.remove(&edge);
        }
        if !wanted_faces.is_empty() {
            face_moves(
                points,
                cells,
                &wanted_faces,
                &protected,
                &protected_edges,
                &mut removed,
                &mut added,
            );
        }
        if added.is_empty() && !wanted_faces.is_empty() {
            super::cavity::restore(points, cells, facets, &map, &mut removed, &mut added);
        }
        if added.is_empty() {
            return Ok(());
        }
        let mut keep = removed.into_iter().map(|removed| !removed);
        cells.retain(|_| keep.next().unwrap());
        cells.extend(added);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_two_to_three_requires_strict_triangle_intersection() {
        let points = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.25, 0.25, 1.),
            Vec3::new(0.25, 0.25, -1.),
            Vec3::new(2., 2., -1.),
        ];
        let cells = replacement(&points, [3, 4], [0, 1, 2]).unwrap();
        let map = incidence(&cells).unwrap();
        assert_eq!(map.values().filter(|(_, b)| b.is_none()).count(), 6);
        assert!(replacement(&points, [3, 5], [0, 1, 2]).is_none());
    }
}

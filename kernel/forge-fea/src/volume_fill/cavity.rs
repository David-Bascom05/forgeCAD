//! Install an exact target facet by retriangulating its connected crossing
//! cavity. A local move is admissible only when both sides can be coned from
//! existing vertices with positive tets and the oriented cavity shell intact.
use super::{Face, Incidence, Tet, incidence, key, opposite, point, same_winding, tet_faces};
use forge_math::{Vec3, predicates::orient3d};
use std::collections::{BTreeMap, BTreeSet};

type Edge = [u32; 2];

fn edge(a: u32, b: u32) -> Edge {
    [a.min(b), a.max(b)]
}

fn triangle_edges([a, b, c]: Face) -> [Edge; 3] {
    [edge(a, b), edge(b, c), edge(c, a)]
}

fn tetra_edges([a, b, c, d]: Tet) -> [Edge; 6] {
    [
        edge(a, b),
        edge(a, c),
        edge(a, d),
        edge(b, c),
        edge(b, d),
        edge(c, d),
    ]
}

fn crosses(points: &[Vec3], [a, b, c]: [Vec3; 3], [u, v]: Edge) -> bool {
    let [u, v] = [u, v].map(|i| points[i as usize]);
    if (0..3).any(|axis| {
        let lo = a[axis].min(b[axis]).min(c[axis]);
        let hi = a[axis].max(b[axis]).max(c[axis]);
        u[axis].max(v[axis]) < lo || u[axis].min(v[axis]) > hi
    }) {
        return false;
    }
    let [a, b, c, u, v] = [a, b, c, u, v].map(point);
    let x = orient3d(a, b, c, u);
    let y = orient3d(a, b, c, v);
    if x == 0. || y == 0. || x.is_sign_positive() == y.is_sign_positive() {
        return false;
    }
    let side = [orient3d(u, v, a, b), orient3d(u, v, b, c), orient3d(u, v, c, a)];
    side.iter()
        .all(|&s| s != 0. && s.is_sign_positive() == side[0].is_sign_positive())
}

fn cone(points: &[Vec3], boundary: &[Face]) -> Option<Vec<Tet>> {
    let vertices = boundary.iter().flatten().copied().collect::<BTreeSet<_>>();
    for apex in vertices {
        let mut cells = Vec::new();
        for &[a, b, c] in boundary.iter().filter(|f| !f.contains(&apex)) {
            let tet = [apex, a, b, c];
            let [a, b, c, d] = tet.map(|v| point(points[v as usize]));
            if orient3d(a, b, c, d) <= 0. {
                cells.clear();
                break;
            }
            cells.push(tet);
        }
        if cells.is_empty() {
            continue;
        }
        let Ok(map) = incidence(&cells) else { continue };
        let exterior = map.values().filter(|(_, b)| b.is_none()).count();
        if exterior == boundary.len()
            && boundary.iter().all(|&f| {
                map.get(&key(f))
                    .is_some_and(|&(a, b)| b.is_none() && same_winding(a.face, f))
            })
        {
            return Some(cells);
        }
    }
    None
}

/// Some shells are star shaped only after clipping one or more visible
/// tetrahedra around an edge. Each clip replaces two or more exterior faces
/// with their oriented complement; the final certificate still checks the
/// complete replacement shell and all pinned constraints.
fn peel_cone(points: &[Vec3], boundary: &[Face], depth: usize, tries: &mut usize) -> Option<Vec<Tet>> {
    if let Some(cells) = cone(points, boundary) {
        return Some(cells);
    }
    if depth == 0 || *tries == 0 {
        return None;
    }
    let vertices = boundary.iter().flatten().copied().collect::<BTreeSet<_>>();
    let shell = boundary
        .iter()
        .copied()
        .map(|f| (key(f), f))
        .collect::<BTreeMap<_, _>>();
    let mut visited = BTreeSet::new();
    let mut candidates = Vec::new();
    for &f in boundary {
        for &apex in &vertices {
            if f.contains(&apex) {
                continue;
            }
            let tet = [apex, f[0], f[1], f[2]];
            let mut sorted = tet;
            sorted.sort_unstable();
            let [a, b, c, d] = tet.map(|v| point(points[v as usize]));
            if orient3d(a, b, c, d) <= 0. || !visited.insert(sorted) {
                continue;
            }
            let mut matched = 0;
            for f in tet_faces(tet) {
                if let Some(&old) = shell.get(&key(f)) {
                    if !same_winding(old, f) {
                        matched = 0;
                        break;
                    }
                    matched += 1;
                }
            }
            if matched >= 2 {
                candidates.push((matched, tet));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (_, tet) in candidates {
        if *tries == 0 {
            break;
        }
        *tries -= 1;
        let mut residual = shell.clone();
        for f in tet_faces(tet) {
            if residual.remove(&key(f)).is_none() {
                residual.insert(key(f), opposite(f));
            }
        }
        let residual = residual.into_values().collect::<Vec<_>>();
        if let Some(mut cells) = peel_cone(points, &residual, depth - 1, tries) {
            cells.push(tet);
            return Some(cells);
        }
    }
    None
}

fn replace(
    points: &[Vec3],
    cells: &[Tet],
    ids: &BTreeSet<usize>,
    target: Face,
    protected: &BTreeSet<Face>,
    protected_edges: &BTreeSet<Edge>,
) -> Option<Vec<Tet>> {
    let mut shell = BTreeMap::new();
    let mut retained_faces = BTreeSet::new();
    let mut retained_edges = BTreeSet::new();
    for &i in ids {
        for face in tet_faces(cells[i]) {
            let k = key(face);
            if shell.remove(&k).is_none() {
                shell.insert(k, face);
            } else if protected.contains(&k) {
                retained_faces.insert(k);
            }
        }
        retained_edges.extend(
            tetra_edges(cells[i])
                .into_iter()
                .filter(|e| protected_edges.contains(e)),
        );
    }

    let [a, b, c] = target.map(|i| point(points[i as usize]));
    let mut boundary = [vec![target], vec![opposite(target)]];
    for &face in shell.values() {
        let signs = face.map(|v| orient3d(a, b, c, point(points[v as usize])));
        let plus = signs.iter().any(|&s| s > 0.);
        let minus = signs.iter().any(|&s| s < 0.);
        if plus == minus {
            return None;
        }
        boundary[usize::from(plus)].push(face);
    }
    let mut replacement = peel_cone(points, &boundary[0], 4, &mut 500)?;
    replacement.extend(peel_cone(points, &boundary[1], 4, &mut 500)?);
    let map = incidence(&replacement).ok()?;
    if !retained_faces.iter().all(|f| map.contains_key(f)) {
        return None;
    }
    for tet in &replacement {
        for edge in tetra_edges(*tet) {
            retained_edges.remove(&edge);
        }
    }
    if !retained_edges.is_empty() {
        return None;
    }

    // The sum of the positive replacement simplices has the same oriented
    // boundary as the old cavity: internal faces cancel, including target.
    // The boundary determines its winding number, hence the occupied volume
    // and multiplicity away from facets. This excludes crossing or overlap.
    if map.values().filter(|(_, b)| b.is_none()).count() != shell.len()
        || !shell.iter().all(|(k, &f)| {
            map.get(k)
                .is_some_and(|&(a, b)| b.is_none() && same_winding(a.face, f))
        })
        || map.get(&key(target)).is_none_or(|(_, b)| b.is_none())
    {
        return None;
    }
    Some(replacement)
}

pub(super) fn restore(
    points: &[Vec3],
    cells: &[Tet],
    facets: &[Face],
    map: &Incidence,
    removed: &mut [bool],
    added: &mut Vec<Tet>,
) {
    let protected = facets.iter().copied().map(key).collect::<BTreeSet<_>>();
    let protected_edges = facets
        .iter()
        .copied()
        .flat_map(triangle_edges)
        .collect::<BTreeSet<_>>();
    let mut stars = BTreeMap::<Edge, Vec<usize>>::new();
    for (i, &tet) in cells.iter().enumerate() {
        for edge in tetra_edges(tet) {
            stars.entry(edge).or_default().push(i);
        }
    }
    let mut budget = 10_000_000usize;
    for &face in facets {
        if map.contains_key(&key(face)) || !triangle_edges(face).iter().all(|e| stars.contains_key(e)) {
            continue;
        }
        let Some(left) = budget.checked_sub(stars.len()) else {
            break;
        };
        budget = left;
        let a = face.map(|i| points[i as usize]);
        let mut ids = BTreeSet::new();
        for (&edge, incident) in &stars {
            if !crosses(points, a, edge) {
                continue;
            }
            if protected_edges.contains(&edge) {
                ids.clear();
                break;
            }
            ids.extend(incident);
        }
        if ids.is_empty() || ids.len() > 100 || ids.iter().any(|&i| removed[i]) {
            continue;
        }
        let Some(replacement) = replace(points, cells, &ids, face, &protected, &protected_edges) else {
            continue;
        };
        for i in ids {
            removed[i] = true;
        }
        added.extend(replacement);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cavity_split_certifies_both_sides_and_refuses_a_locked_internal_face() {
        let p = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::new(0.25, 0.25, 1.),
            Vec3::new(0.25, 0.25, -1.),
        ];
        let fan = [[3, 4, 0, 1], [3, 4, 1, 2], [3, 4, 2, 0]].map(|mut t| {
            let [a, b, c, d] = t.map(|i| point(p[i as usize]));
            if orient3d(a, b, c, d) < 0. {
                t.swap(0, 1);
            }
            t
        });
        let ids = [0, 1, 2].into();
        let target = [0, 1, 2];
        let chosen = replace(&p, &fan, &ids, target, &BTreeSet::new(), &BTreeSet::new()).unwrap();
        assert_eq!(chosen.len(), 2);
        assert!(incidence(&chosen).unwrap()[&target].1.is_some());
        assert!(replace(&p, &fan, &ids, target, &[[0, 3, 4]].into(), &BTreeSet::new()).is_none());
    }
}

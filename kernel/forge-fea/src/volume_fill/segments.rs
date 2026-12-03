//! Recover a missing piecewise-linear constraint by subdividing both incident
//! facets at a shared point. Strict PLCs require exact construction. CAD
//! callers may allow certified, bounded coordinate rounding. CAD elevation consumes the
//! split history to recover the actual curve parameter or owning surface.
use super::{Face, point};
use forge_math::{
    Vec3,
    exact::{Dy, DyV3},
    predicates::orient3d,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentSplit {
    /// New point and earlier endpoints in the returned volume point array.
    pub node: u32,
    pub edge: [u32; 2],
    /// Exact affine parameter from edge[0] to edge[1] on the linear constraint.
    pub fraction: f64,
    /// Original input facets on each side, carried through recursive splits.
    pub parents: [usize; 2],
}

fn edges([a, b, c]: Face) -> [[u32; 2]; 3] {
    [[a, b], [b, c], [c, a]].map(|[i, j]| [i.min(j), i.max(j)])
}

fn coordinate_key(v: Vec3) -> [u64; 3] {
    [v.x, v.y, v.z].map(|n| if n == 0. { 0 } else { n.to_bits() })
}

fn exact_point(a: Vec3, b: Vec3, t: f64) -> Option<Vec3> {
    let parameter = Dy::from_f64(t);
    let component = |axis: usize| {
        let a = Dy::from_f64(a[axis]);
        let target = a.add(&Dy::from_f64(b[axis]).sub(&a).mul(&parameter));
        let near = target.to_f64_near();
        // Conversion proposes a value; exact equality authorizes it. Checking
        // both neighbors also handles conversion near the subnormal limit.
        [near, near.next_down(), near.next_up()]
            .into_iter()
            .find(|x| x.is_finite() && target.sub(&Dy::from_f64(*x)).is_zero())
    };
    Some(Vec3::new(component(0)?, component(1)?, component(2)?))
}

/// Round a CAD construction to nearest-even binary64 and certify the displacement
/// against this recovery round's physical length budget, using dyadic arithmetic.
pub(super) fn round_construction(target: [Dy; 3], tolerance: f64) -> Option<Vec3> {
    if !tolerance.is_finite() || tolerance < 0. {
        return None;
    }
    let mut squared = Dy::zero();
    let mut rounded = [0.; 3];
    for (i, value) in target.iter().enumerate() {
        let near = value.to_f64_near();
        let (coord, error) = [near, near.next_down(), near.next_up()]
            .into_iter()
            .find_map(|candidate| {
                if !candidate.is_finite() {
                    return None;
                }
                let dy = Dy::from_f64(candidate);
                let diff = value.sub(&dy);
                if diff.is_zero() {
                    return Some((candidate, diff));
                }
                let neighbor = if diff.signum() > 0 {
                    candidate.next_up()
                } else {
                    candidate.next_down()
                };
                if !neighbor.is_finite() {
                    return None;
                }
                let spacing = Dy::from_f64(neighbor).sub(&dy).abs();
                let half_test = diff.abs().scale2(1).cmp_dy(&spacing);
                (half_test.is_lt() || (half_test.is_eq() && candidate.to_bits() & 1 == 0))
                    .then_some((candidate, diff))
            })?;
        rounded[i] = coord;
        squared = squared.add(&error.mul(&error));
    }
    let budget = Dy::from_f64(tolerance);
    (squared.cmp_dy(&budget.mul(&budget)).is_le()).then(|| Vec3::new(rounded[0], rounded[1], rounded[2]))
}

/// On the parent's dominant exact projection every child must retain strict
/// winding. In particular, a rounded interior point may not collapse a child.
pub(super) fn keeps_winding(parent: [Vec3; 3], children: &[[Vec3; 3]]) -> bool {
    let normal = |[a, b, c]: [Vec3; 3]| {
        let dy = |p: Vec3| DyV3::from_f64(p.x, p.y, p.z);
        let a = dy(a);
        let n = dy(b).sub(&a).cross(&dy(c).sub(&a));
        [n.x, n.y, n.z]
    };
    let parent = normal(parent);
    let axis = (0..3)
        .max_by(|&i, &j| parent[i].abs().cmp_dy(&parent[j].abs()))
        .unwrap();
    let sign = parent[axis].signum();
    sign != 0 && children.iter().all(|&child| normal(child)[axis].signum() == sign)
}

fn split_face(face: Face, edge: [u32; 2], m: u32) -> [Face; 2] {
    let i = edges(face)
        .iter()
        .position(|e| *e == edge)
        .expect("facet incident to selected edge");
    let (a, b, c) = (face[i], face[(i + 1) % 3], face[(i + 2) % 3]);
    [[a, m, c], [m, b, c]]
}

/// Select a deterministic batch with disjoint incident facets. Zero splits
/// means every feature edge already exists. The caller bounds total retries.
pub(super) fn split_missing(
    points: &mut Vec<Vec3>,
    faces: &mut Vec<Face>,
    labels: &mut Vec<u32>,
    parents: &mut Vec<usize>,
    available: &BTreeSet<Face>,
    limit: usize,
    cad_tolerance: Option<f64>,
) -> Result<Vec<SegmentSplit>, String> {
    if faces.len() != labels.len() || faces.len() != parents.len() {
        return Err("missing owner of PLC facet".into());
    }
    let present: BTreeSet<_> = available.iter().flat_map(|&t| edges(t)).collect();
    let mut missing: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
    for (i, &face) in faces.iter().enumerate() {
        for edge in edges(face) {
            if !present.contains(&edge) {
                missing.entry(edge).or_default().push(i);
            }
        }
    }
    let mut occupied: BTreeSet<_> = points.iter().copied().map(coordinate_key).collect();
    let mut used = BTreeSet::new();
    let mut planned = Vec::new();
    let mut refused = None;
    for (edge, incident) in missing {
        let [i, j] = incident[..] else {
            return Err(format!("missing PLC edge {edge:?} is not two-sided"));
        };
        if used.contains(&i) || used.contains(&j) {
            continue;
        }
        if labels[i] == labels[j] {
            let [a, b, c] = faces[i].map(|n| point(points[n as usize]));
            let off = *faces[j]
                .iter()
                .find(|n| !edge.contains(n))
                .ok_or("duplicate PLC facet")?;
            if orient3d(a, b, c, point(points[off as usize])) == 0. {
                continue;
            } // An interior diagonal of the same plane patch.
        }
        if limit == 0 {
            return Err(format!(
                "boundary segment recovery budget reached at edge {edge:?}"
            ));
        }
        let [a, b] = edge.map(|n| points[n as usize]);
        let candidate = [0.5, 0.375, 0.625, 0.25, 0.75, 0.125, 0.875]
            .into_iter()
            .find_map(|t| {
                let p = exact_point(a, b, t)?;
                (!occupied.contains(&coordinate_key(p))).then_some((p, t))
            })
            .or_else(|| {
                let budget = cad_tolerance?;
                let target = std::array::from_fn(|i| Dy::from_f64(a[i]).add(&Dy::from_f64(b[i])).scale2(-1));
                let p = round_construction(target, budget)?;
                if occupied.contains(&coordinate_key(p)) {
                    return None;
                }
                for owner in [i, j] {
                    let off = *faces[owner].iter().find(|v| !edge.contains(v))?;
                    let c = points[off as usize];
                    if !keeps_winding([a, b, c], &[[a, p, c], [p, b, c]]) {
                        return None;
                    }
                }
                Some((p, 0.5))
            });
        let Some((p, fraction)) = candidate else {
            refused.get_or_insert(edge);
            continue;
        };
        let node = u32::try_from(points.len() + planned.len())
            .map_err(|_| "PLC recovery exceeds node index range")?;
        let split = SegmentSplit {
            node,
            edge,
            fraction,
            parents: [parents[i], parents[j]],
        };
        occupied.insert(coordinate_key(p));
        used.extend([i, j]);
        planned.push((split, p, [i, j]));
        if planned.len() == limit {
            break;
        }
    }
    if planned.is_empty()
        && let Some(edge) = refused
    {
        let why = if cad_tolerance.is_some() {
            "cannot certify a free, orientation-preserving CAD split"
        } else {
            "cannot exactly represent a free interior split"
        };
        return Err(format!("{why} on missing boundary edge {edge:?}"));
    }
    let mut history = Vec::with_capacity(planned.len());
    for (split, p, incidence) in planned {
        points.push(p);
        for i in incidence {
            let [left, right] = split_face(faces[i], split.edge, split.node);
            faces[i] = left;
            faces.push(right);
            labels.push(labels[i]);
            parents.push(parents[i]);
        }
        history.push(split);
    }
    Ok(history)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two triangles with opposed winding across their common edge. Their four
    // perimeter edges exist in the available faces, but their diagonal does not.
    fn available() -> BTreeSet<Face> {
        [[0, 2, 3], [1, 2, 3]].into_iter().collect()
    }

    #[test]
    fn two_sided_split_preserves_winding_labels_and_original_parents() {
        let mut points = vec![Vec3::ZERO, Vec3::X * 4., Vec3::Y, Vec3::Z];
        let mut faces = vec![[0, 1, 2], [1, 0, 3]];
        let mut labels = vec![17, 23];
        let mut parents = vec![70, 90];
        let history = split_missing(
            &mut points,
            &mut faces,
            &mut labels,
            &mut parents,
            &available(),
            8,
            None,
        )
        .unwrap();
        assert_eq!(
            history,
            [SegmentSplit {
                node: 4,
                edge: [0, 1],
                fraction: 0.5,
                parents: [70, 90]
            }]
        );
        assert_eq!(points[4], Vec3::X * 2.);
        assert_eq!(faces, [[0, 4, 2], [1, 4, 3], [4, 1, 2], [4, 0, 3]]);
        assert_eq!(labels, [17, 23, 17, 23]);
        assert_eq!(parents, [70, 90, 70, 90]);
    }

    #[test]
    fn coplanar_same_owner_diagonal_is_free_but_a_crease_is_protected() {
        let mut points = vec![Vec3::ZERO, Vec3::X + Vec3::Y, Vec3::Y, Vec3::X];
        let mut faces = vec![[0, 1, 2], [1, 0, 3]];
        let mut labels = vec![1; 2];
        let mut parents = vec![5, 9];
        assert!(
            split_missing(
                &mut points,
                &mut faces,
                &mut labels,
                &mut parents,
                &available(),
                8,
                None
            )
            .unwrap()
            .is_empty()
        );
        points[3].z = f64::from_bits(1);
        assert_eq!(
            split_missing(
                &mut points,
                &mut faces,
                &mut labels,
                &mut parents,
                &available(),
                8,
                None
            )
            .unwrap()
            .len(),
            1
        );
    }

    #[test]
    fn adjacent_coordinates_refuse_without_mutating_input() {
        let mut points = vec![Vec3::X, Vec3::new(1_f64.next_up(), 0., 0.), Vec3::Y, Vec3::Z];
        let mut faces = vec![[0, 1, 2], [1, 0, 3]];
        let mut labels = vec![17, 23];
        let mut parents = vec![9, 6];
        let before = (points.clone(), faces.clone(), labels.clone(), parents.clone());
        assert!(
            split_missing(
                &mut points,
                &mut faces,
                &mut labels,
                &mut parents,
                &available(),
                4,
                None
            )
            .unwrap_err()
            .contains("exactly represent")
        );
        assert_eq!((points, faces, labels, parents), before);
    }

    #[test]
    fn cad_rounding_requires_exact_physical_budget_and_both_incident_child_windings() {
        let fixture = |third: Vec3, budget: Option<f64>| {
            let mut points = vec![Vec3::X, Vec3::new(1_f64.next_up(), 4., 0.), third, Vec3::Z];
            let mut faces = vec![[0, 1, 2], [1, 0, 3]];
            let mut labels = vec![1, 2];
            let mut parents = vec![3, 4];
            let result = split_missing(
                &mut points,
                &mut faces,
                &mut labels,
                &mut parents,
                &available(),
                1,
                budget,
            );
            (result, points)
        };
        let third = Vec3::new(3., 5., 0.);
        assert!(fixture(third, None).0.is_err());
        assert!(fixture(third, Some(1e-18)).0.is_err());
        let (result, points) = fixture(third, Some(1e-12));
        assert_eq!(result.unwrap()[0].fraction, 0.5);
        assert_eq!(points[4], Vec3::new(1., 2., 0.));
        let (result, points) = fixture(Vec3::new(1., 3., 0.), Some(1e-12));
        assert!(result.is_err());
        assert_eq!(points.len(), 4);
    }
}

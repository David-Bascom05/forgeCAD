//! Match alternate triangulations of an exactly coplanar CAD patch in an embedded
//! tetrahedral complex. Its oriented perimeter includes every inner trim loop.
use super::BoundaryFacet;
use forge_math::{
    Point2, Point3, Vec3,
    predicates::{orient2d, orient3d},
};
use std::collections::{BTreeMap, BTreeSet};

type Edge = (u32, u32);
#[derive(Debug)]
pub(super) enum Failure {
    Invalid(&'static str),
    Gap {
        facet: usize,
        edge: Edge,
        patch: u32,
        interior: bool,
        /// One unresolved facet of each later failing patch component, in input order.
        others: Vec<usize>,
    },
}

impl Failure {
    pub(super) fn target_facet(&self) -> Option<usize> {
        match self {
            Self::Invalid(_) => None,
            Self::Gap { facet, .. } => Some(*facet),
        }
    }

    /// The first gap's facet, then one of each later failing component's.
    pub(super) fn target_facets(&self) -> Vec<usize> {
        match self {
            Self::Invalid(_) => Vec::new(),
            Self::Gap { facet, others, .. } => {
                std::iter::once(*facet).chain(others.iter().copied()).collect()
            }
        }
    }
}
impl From<&'static str> for Failure {
    fn from(message: &'static str) -> Self {
        Self::Invalid(message)
    }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) => f.write_str(message),
            Self::Gap {
                edge: (v, w),
                patch,
                interior: true,
                ..
            } => write!(f, "unrecovered interior of patch {patch} near edge {v}-{w}"),
            Self::Gap {
                edge: (v, w),
                patch,
                interior: false,
                ..
            } => write!(f, "unrecovered boundary segment {v}-{w} on patch {patch}"),
        }
    }
}
fn edges([a, b, c]: [u32; 3]) -> [Edge; 3] {
    [(a, b), (b, c), (c, a)]
}
fn key((a, b): Edge) -> Edge {
    (a.min(b), a.max(b))
}
fn sorted(mut t: [u32; 3]) -> [u32; 3] {
    t.sort_unstable();
    t
}
fn p3(v: Vec3) -> Point3 {
    Point3::new(v.x, v.y, v.z)
}
fn projected(p: Point3, axis: usize) -> Point2 {
    match axis {
        0 => Point2::new(p.y, p.z),
        1 => Point2::new(p.z, p.x),
        _ => Point2::new(p.x, p.y),
    }
}

pub(super) fn recover(
    points: &[Vec3],
    input: &[[u32; 3]],
    labels: &[u32],
    available: &BTreeSet<[u32; 3]>,
) -> Result<Vec<BoundaryFacet>, Failure> {
    if input.len() != labels.len() {
        return Err("boundary label count differs from facet count".into());
    }
    let mut incidence: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for (i, &t) in input.iter().enumerate() {
        for e in edges(t) {
            incidence.entry(key(e)).or_default().push(i);
        }
    }
    let mut candidates = vec![Vec::new(); points.len()];
    for &t in available {
        for v in t {
            candidates[v as usize].push(t);
        }
    }
    let xyz: Vec<_> = points.iter().copied().map(p3).collect();
    let mut visited = vec![false; input.len()];
    let mut result = Vec::with_capacity(input.len());
    let mut gap = None;
    let mut others = Vec::new();
    for seed in 0..input.len() {
        if visited[seed] {
            continue;
        }
        let anchor = input[seed].map(|v| xyz[v as usize]);
        let [a, b, c] = anchor;
        let mut component = Vec::new();
        let mut work = vec![seed];
        visited[seed] = true;
        while let Some(f) = work.pop() {
            component.push(f);
            for e in edges(input[f]) {
                for &g in &incidence[&key(e)] {
                    if visited[g] || labels[g] != labels[seed] {
                        continue;
                    }
                    let off = *input[g]
                        .iter()
                        .find(|&&v| v != e.0 && v != e.1)
                        .ok_or("invalid boundary facet")?;
                    if orient3d(a, b, c, xyz[off as usize]) == 0. {
                        visited[g] = true;
                        work.push(g);
                    }
                }
            }
        }
        match patch(
            &xyz,
            input,
            labels,
            available,
            &candidates,
            seed,
            anchor,
            &component,
        ) {
            Ok(facets) => result.extend(facets),
            Err(Failure::Gap { facet, .. }) if gap.is_some() => others.push(facet),
            Err(failure @ Failure::Gap { .. }) => gap = Some(failure),
            Err(invalid) => return Err(invalid),
        }
    }
    match gap {
        Some(Failure::Gap {
            facet,
            edge,
            patch,
            interior,
            ..
        }) => Err(Failure::Gap {
            facet,
            edge,
            patch,
            interior,
            others,
        }),
        Some(invalid) => Err(invalid),
        None => Ok(result),
    }
}

/// Recover one coplanar component of a patch, seeded at `seed` with plane `anchor`.
#[allow(clippy::too_many_arguments)]
fn patch(
    xyz: &[Point3],
    input: &[[u32; 3]],
    labels: &[u32],
    available: &BTreeSet<[u32; 3]>,
    candidates: &[Vec<[u32; 3]>],
    seed: usize,
    anchor: [Point3; 3],
    component: &[usize],
) -> Result<Vec<BoundaryFacet>, Failure> {
    let mut result = Vec::new();
    {
        if component.iter().all(|&f| available.contains(&sorted(input[f]))) {
            return Ok(component
                .iter()
                .map(|&parent| BoundaryFacet {
                    nodes: input[parent],
                    parent,
                })
                .collect());
        }
        let mut border = BTreeMap::new();
        let mut members = BTreeSet::new();
        for &f in component {
            for (v, w) in edges(input[f]) {
                members.insert(v);
                if border.remove(&(w, v)).is_none() && border.insert((v, w), f).is_some() {
                    return Err("overlapping or inconsistently oriented input patch".into());
                }
            }
        }
        // Work in an injective projection of this plane. Predicate signs, including
        // coplanarity above, are exact for the supplied floating-point coordinates.
        let (axis, sign) = (0..3)
            .find_map(|axis| {
                let [p, q, r] = anchor.map(|v| projected(v, axis));
                let s = orient2d(p, q, r);
                (s != 0.).then_some((axis, s.signum()))
            })
            .ok_or("degenerate patch plane")?;
        let mut facets = Vec::new();
        let mut left = BTreeMap::new();
        for &v in &members {
            for &t in &candidates[v as usize] {
                if t[0] != v || !members.contains(&t[1]) || !members.contains(&t[2]) {
                    continue;
                }
                let [p, q, r] = t.map(|n| projected(xyz[n as usize], axis));
                let s = orient2d(p, q, r);
                if s == 0. {
                    continue;
                }
                let mut oriented = t;
                if s.signum() != sign {
                    oriented.swap(1, 2);
                }
                let j = facets.len();
                for e in edges(oriented) {
                    if left.insert(e, j).is_some() {
                        return Err("overlapping tetrahedral faces in patch plane".into());
                    }
                }
                facets.push(oriented);
            }
        }
        let mut stack = Vec::new();
        for (&e, &facet) in &border {
            stack.push(*left.get(&e).ok_or(Failure::Gap {
                facet,
                edge: e,
                patch: labels[seed],
                interior: false,
                others: Vec::new(),
            })?);
        }
        let mut used = BTreeSet::new();
        let mut actual = BTreeSet::new();
        while let Some(j) = stack.pop() {
            if !used.insert(j) {
                continue;
            }
            for (v, w) in edges(facets[j]) {
                if border.contains_key(&(v, w)) {
                    actual.insert((v, w));
                } else if let Some(&k) = left.get(&(w, v)) {
                    stack.push(k);
                } else {
                    // A replacement diagonal may have no exact authored edge. Target
                    // an unresolved triangle on this patch, preferring one sharing
                    // both endpoints, then one sharing a single vertex.
                    let facet = component
                        .iter()
                        .copied()
                        .filter(|&f| !available.contains(&sorted(input[f])))
                        .min_by_key(|&f| {
                            (
                                2 - usize::from(input[f].contains(&v)) - usize::from(input[f].contains(&w)),
                                f,
                            )
                        })
                        .expect("component has an unavailable input facet");
                    return Err(Failure::Gap {
                        facet,
                        edge: (v, w),
                        patch: labels[seed],
                        interior: true,
                        others: Vec::new(),
                    });
                }
            }
        }
        if !actual.iter().eq(border.keys()) || used.is_empty() {
            return Err("incomplete coplanar boundary recovery".into());
        }
        // Available facets belong to one embedded Delaunay complex, so interiors
        // cannot cross. Equal oriented boundaries then imply equal planar coverage.
        result.extend(used.into_iter().map(|j| BoundaryFacet {
            nodes: facets[j],
            parent: seed,
        }));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_planar_diagonal_is_free_only_within_one_owner() {
        let points = [Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y];
        let input = [[0, 1, 2], [2, 3, 0]];
        let available = [[0, 1, 3], [1, 2, 3]].into_iter().collect();
        let recovered = recover(&points, &input, &[9, 9], &available).unwrap();
        assert_eq!(recovered.len(), 2);
        assert_eq!(
            recovered.iter().map(|f| sorted(f.nodes)).collect::<BTreeSet<_>>(),
            available
        );
        assert!(recover(&points, &input, &[9, 7], &available).is_err());
    }

    #[test]
    fn every_failing_component_names_a_facet() {
        // two separate squares, neither diagonal available: two gaps, one per component
        let points = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::X + Vec3::Y,
            Vec3::Y,
            Vec3::Z * 5.,
            Vec3::Z * 5. + Vec3::X,
            Vec3::Z * 5. + Vec3::X + Vec3::Y,
            Vec3::Z * 5. + Vec3::Y,
        ];
        let input = [[0, 1, 2], [2, 3, 0], [4, 5, 6], [6, 7, 4]];
        let failure = recover(&points, &input, &[1, 1, 2, 2], &BTreeSet::new()).unwrap_err();
        let targets = failure.target_facets();
        assert_eq!(targets.len(), 2);
        assert_eq!(failure.target_facet(), Some(targets[0]));
        assert!(targets[0] < 2 && targets[1] >= 2, "{targets:?}");
    }

    #[test]
    fn alternate_cap_diagonals_preserve_the_inner_loop() {
        let points = [
            (0., 0.),
            (4., 0.),
            (4., 4.),
            (0., 4.),
            (1., 1.),
            (3., 1.),
            (3., 3.),
            (1., 3.),
        ]
        .map(|(x, y)| Vec3::new(x, y, 0.));
        let mut input = Vec::new();
        let mut alternate = BTreeSet::new();
        for i in 0..4 {
            let j = (i + 1) % 4;
            input.extend([[i, j, 4 + j], [i, 4 + j, 4 + i]]);
            alternate.extend([sorted([i, j, 4 + i]), sorted([j, 4 + j, 4 + i])]);
        }
        let mut available = alternate.clone();
        available.extend([[4, 5, 6], [4, 6, 7]]);
        let recovered = recover(&points, &input, &[1; 8], &available).unwrap();
        assert_eq!(
            recovered.iter().map(|f| sorted(f.nodes)).collect::<BTreeSet<_>>(),
            alternate
        );
    }

    #[test]
    fn missing_segment_identifies_its_source_after_a_recovered_alternate_patch() {
        let points = [
            (0., 0.),
            (1., 0.),
            (1., 1.),
            (0., 1.),
            (2., 0.),
            (3., 0.),
            (2., 1.),
        ]
        .map(|(x, y)| Vec3::new(x, y, 0.));
        let input = [[0, 1, 2], [0, 2, 3], [4, 5, 6]];
        let available = BTreeSet::from([[0, 1, 3], [1, 2, 3]]);
        let gap = recover(&points, &input, &[11, 11, 13], &available).unwrap_err();
        assert_eq!(gap.target_facet(), Some(2));
        assert_eq!(gap.to_string(), "unrecovered boundary segment 4-5 on patch 13");
    }
}

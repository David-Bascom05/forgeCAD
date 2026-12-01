//! A conforming surface may intersect only at its shared topological subfaces.
//! Use predicate signs instead of computing intersection locations.
use forge_math::{
    Point2, Point3,
    predicates::{orient2d, orient3d},
};

type Face = [u32; 3];

fn projected(p: Point3, axis: usize) -> Point2 {
    match axis {
        0 => Point2::new(p.y, p.z),
        1 => Point2::new(p.z, p.x),
        _ => Point2::new(p.x, p.y),
    }
}
fn edges(t: Face) -> [[u32; 2]; 3] {
    [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]
}
fn opposite(a: f64, b: f64) -> bool {
    (a < 0. && b > 0.) || (a > 0. && b < 0.)
}
fn mixed(signs: [f64; 3]) -> bool {
    signs.iter().any(|s| *s < 0.) && signs.iter().any(|s| *s > 0.)
}

fn segment_hits(points: &[Point3], edge: [u32; 2], face: Face, signs: [f64; 2]) -> bool {
    if edge.iter().all(|n| face.contains(n)) {
        return false;
    }
    let [a, b] = edge.map(|i| points[i as usize]);
    let [u, v, w] = face.map(|i| points[i as usize]);
    if opposite(signs[0], signs[1]) {
        return !mixed([orient3d(a, b, u, v), orient3d(a, b, v, w), orient3d(a, b, w, u)]);
    }
    if signs.iter().all(|s| *s != 0.) {
        return false;
    }
    let axis = (0..3)
        .find(|&k| orient2d(projected(u, k), projected(v, k), projected(w, k)) != 0.)
        .expect("verified nondegenerate triangle");
    let proj = |i: u32| projected(points[i as usize], axis);
    let in_triangle = |n| !mixed(edges(face).map(|[x, y]| orient2d(proj(x), proj(y), proj(n))));
    if (0..2).any(|i| signs[i] == 0. && !face.contains(&edge[i]) && in_triangle(edge[i])) {
        return true;
    }
    if signs != [0., 0.] {
        return false;
    }
    // Both endpoints may be outside while the coplanar segment passes through
    // the triangle, including the case in which it passes exactly through a vertex.
    let [a, b] = edge.map(proj);
    for [i, j] in edges(face) {
        let c = proj(i);
        let d = proj(j);
        let sc = orient2d(a, b, c);
        if sc == 0.
            && !edge.contains(&i)
            && c.x >= a.x.min(b.x)
            && c.x <= a.x.max(b.x)
            && c.y >= a.y.min(b.y)
            && c.y <= a.y.max(b.y)
        {
            return true;
        }
        if opposite(sc, orient2d(a, b, d)) && opposite(orient2d(c, d, a), orient2d(c, d, b)) {
            return true;
        }
    }
    false
}

fn intersects(points: &[Point3], a: Face, b: Face) -> bool {
    for (t, s) in [(a, b), (b, a)] {
        let [u, v, w] = s.map(|i| points[i as usize]);
        let signs = t.map(|n| {
            if s.contains(&n) {
                0.
            } else {
                orient3d(u, v, w, points[n as usize])
            }
        });
        if signs.iter().all(|v| *v > 0.) || signs.iter().all(|v| *v < 0.) {
            return false;
        }
        for i in 0..3 {
            let j = (i + 1) % 3;
            if segment_hits(points, [t[i], t[j]], s, [signs[i], signs[j]]) {
                return true;
            }
        }
    }
    false
}

pub(super) fn check(points: &[Point3], faces: &[Face]) -> Result<(), String> {
    // The caller already checked indices, nondegeneracy, unique faces and orientation.
    let bounds: Vec<[[f64; 2]; 3]> = faces
        .iter()
        .map(|t| {
            let vs = t.map(|i| points[i as usize].to_vec());
            std::array::from_fn(|k| {
                [
                    vs[0][k].min(vs[1][k]).min(vs[2][k]),
                    vs[0][k].max(vs[1][k]).max(vs[2][k]),
                ]
            })
        })
        .collect();
    let mut best = Vec::new();
    let mut cost = u64::MAX;
    let mut axis = 0;
    for k in [0, 1, 2] {
        let mut order: Vec<_> = (0..faces.len()).collect();
        order.sort_unstable_by(|&a, &b| bounds[a][k][0].total_cmp(&bounds[b][k][0]).then(a.cmp(&b)));
        let starts: Vec<_> = order.iter().map(|&i| bounds[i][k][0]).collect();
        let count = order
            .iter()
            .enumerate()
            .map(|(pos, &i)| (starts.partition_point(|x| *x <= bounds[i][k][1]) - pos - 1) as u64)
            .sum();
        if count < cost {
            cost = count;
            axis = k;
            best = order;
        }
    }
    if cost > 64_000_000 {
        return Err("surface intersection audit exceeds broad-phase work limit".into());
    }
    for (pos, &i) in best.iter().enumerate() {
        for &j in &best[pos + 1..] {
            if bounds[j][axis][0] > bounds[i][axis][1] {
                break;
            }
            if (0..3).all(|k| bounds[i][k][1] >= bounds[j][k][0] && bounds[j][k][1] >= bounds[i][k][0])
                && intersects(points, faces[i], faces[j])
            {
                return Err(format!(
                    "surface triangles {} and {} intersect outside their shared topology",
                    i + 1,
                    j + 1
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_edge_vertex_and_near_miss_are_distinct_from_penetration() {
        let p = [
            (0., 0., 0.),
            (2., 0., 0.),
            (0., 2., 0.),
            (0., -1., 0.),
            (0.5, 0.5, -1.),
            (0.5, 0.5, 1.),
            (2., 2., 1.),
            (-1., -1., 0.),
            (3., 0., 0.),
            (1., 0., 0.),
            (0., 0., 1e-200),
            (2., 0., 1e-200),
            (0., 2., 1e-200),
        ]
        .map(|(x, y, z)| Point3::new(x, y, z));
        for face in [[1, 0, 3], [0, 7, 3], [10, 11, 12], [0, 1, 12]] {
            assert!(check(&p, &[[0, 1, 2], face]).is_ok(), "{face:?}");
        }
        for face in [[4, 5, 6], [0, 8, 6], [9, 8, 6]] {
            assert!(check(&p, &[[0, 1, 2], face]).is_err(), "{face:?}");
        }
    }
}

//! Small-strain, isotropic Tet10 elasticity. Lengths in mm, forces in N, stresses in MPa.
use forge_math::Vec3;
use forge_thermo::sparse::{Blocks, solve_fixed};

/// VTK quadratic tetrahedron edge order.
pub const EDGES: [(usize, usize); 6] = [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)];
const DL: [Vec3; 4] = [Vec3::new(-1., -1., -1.), Vec3::X, Vec3::Y, Vec3::Z];

pub struct Mesh {
    pub points: Vec<Vec3>,
    pub cells: Vec<[usize; 10]>,
    pub fixed: Vec<usize>,
    /// Straight-sided six-node triangles, corners first. Each carries uniform traction.
    pub loaded: Vec<[usize; 6]>,
}

pub struct ResultField {
    pub u: Vec<Vec3>,
    pub reaction: Vec3,
    /// Sum of support and load moments about the first mesh node (N mm).
    pub moment_error: Vec3,
    pub loaded_area: f64,
    pub volume: f64,
    pub mean_loaded_u: Vec3,
    /// Axial normal stress at the element centre in the applied force direction.
    pub axial_mpa: Vec<f64>,
    pub free_residual_n: f64,
}

fn derivatives(l: [f64; 4]) -> [Vec3; 10] {
    let mut d = [Vec3::ZERO; 10];
    for i in 0..4 {
        d[i] = DL[i] * (4. * l[i] - 1.);
    }
    for (e, (a, b)) in EDGES.into_iter().enumerate() {
        d[4 + e] = (DL[a] * l[b] + DL[b] * l[a]) * 4.;
    }
    d
}

fn jacobian(x: &[Vec3; 10], d: &[Vec3; 10]) -> [Vec3; 3] {
    std::array::from_fn(|i| (1..10).fold(Vec3::ZERO, |v, a| v + (x[a] - x[0]) * d[a][i]))
}

fn det(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    a.dot(b.cross(c))
}

/// J is affine in barycentric coordinates. Multilinearity expresses det(J) as a cubic
/// Bernstein polynomial; each coefficient is the symmetrized mixed-column determinant.
fn positive_volume(x: &[Vec3; 10]) -> Option<f64> {
    let j: [[Vec3; 3]; 4] = std::array::from_fn(|i| {
        let mut l = [0.; 4];
        l[i] = 1.;
        jacobian(x, &derivatives(l))
    });
    let scale = j.iter().flatten().map(|v| v.length()).fold(0., f64::max);
    let margin = 128. * f64::EPSILON * scale * scale * scale;
    let mut total = 0.;
    for a in 0..4 {
        for b in a..4 {
            for c in b..4 {
                let mut sum = 0.;
                for (i, k, m) in [(a, b, c), (a, c, b), (b, a, c), (b, c, a), (c, a, b), (c, b, a)] {
                    sum += det(j[i][0], j[k][1], j[m][2]);
                }
                if !sum.is_finite() || sum <= 6. * margin {
                    return None;
                }
                total += sum;
            }
        }
    }
    // Each of the 20 cubic Bernstein basis functions integrates to 1/120 on the
    // reference tetrahedron. Each symmetrized coefficient above is six times its mean.
    Some(total / 720.)
}

fn gradients(x: &[Vec3; 10], l: [f64; 4]) -> ([Vec3; 10], f64) {
    let d = derivatives(l);
    let [a, b, c] = jacobian(x, &d);
    let cof = [b.cross(c), c.cross(a), a.cross(b)];
    let volume = a.dot(cof[0]);
    (
        d.map(|g| (cof[0] * g.x + cof[1] * g.y + cof[2] * g.z) / volume),
        volume,
    )
}

pub fn solve(mesh: &Mesh, young: f64, nu: f64, force: Vec3) -> Result<ResultField, String> {
    if !(young.is_finite()
        && young > 0.
        && nu > -1.
        && nu < 0.5
        && force.length().is_finite()
        && force.length() > 0.)
    {
        return Err("invalid elastic material or total force".into());
    }
    let n = mesh.points.len();
    if mesh.cells.is_empty()
        || mesh.loaded.is_empty()
        || mesh.fixed.is_empty()
        || mesh
            .cells
            .iter()
            .flatten()
            .chain(mesh.loaded.iter().flatten())
            .chain(&mesh.fixed)
            .any(|&a| a >= n)
    {
        return Err("empty domain, missing boundary, or invalid node reference".into());
    }
    let mu = young / (2. * (1. + nu));
    let lambda = 2. * mu * nu / (1. - 2. * nu);
    let groups: Vec<_> = mesh.cells.iter().map(|t| t.as_slice()).collect();
    let mut k = Blocks::new(n, &groups);
    let mut weights = vec![0.; n];
    let mut area = 0.;
    for &face in &mesh.loaded {
        let [a, b, c] = [face[0], face[1], face[2]].map(|i| mesh.points[i]);
        let ar = (b - a).cross(c - a).length() * 0.5;
        area += ar;
        // The integral of a corner shape is zero; each midside shape integrates to A/3.
        for &i in &face[3..] {
            weights[i] += ar / 3.;
        }
    }
    if !area.is_finite() || area <= 0. {
        return Err("zero loaded area".into());
    }
    let small = (5. - 5_f64.sqrt()) / 20.;
    let mut volume = 0.;
    for (id, cell) in mesh.cells.iter().enumerate() {
        let x = cell.map(|a| mesh.points[a]);
        volume += positive_volume(&x)
            .ok_or_else(|| format!("cell {id}: curved Jacobian positivity check failed; refine the mesh"))?;
        let slots = cell.map(|a| cell.map(|b| k.at(a, b)));
        for q in 0..4 {
            let mut l = [small; 4];
            l[q] = 1. - 3. * small;
            let (g, j) = gradients(&x, l);
            for a in 0..10 {
                for b in 0..10 {
                    let block = &mut k.val[slots[a][b]];
                    let diagonal = mu * g[a].dot(g[b]);
                    for i in 0..3 {
                        for h in 0..3 {
                            let v = lambda * g[a][i] * g[b][h]
                                + mu * g[a][h] * g[b][i]
                                + if i == h { diagonal } else { 0. };
                            block[3 * i + h] += v * (j / 24.);
                        }
                    }
                }
            }
        }
    }
    let mut mask = vec![7; n];
    for &a in &mesh.fixed {
        mask[a] = 0;
    }
    let xy = mesh.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
    let loads = weights
        .iter()
        .map(|w| std::array::from_fn(|i| force[i] * (w / area)))
        .collect::<Vec<_>>();
    let disp = solve_fixed(&k, &xy, &mask, &loads)
        .ok_or("stiffness is not positive definite; check restraints and mesh")?;
    let u: Vec<_> = disp.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    let mut reaction = Vec3::ZERO;
    let mut moment_error = Vec3::ZERO;
    let mut span: f64 = 0.;
    let mut residual2 = 0.;
    let mut mean = Vec3::ZERO;
    for a in 0..n {
        let mut internal = [0.; 3];
        for (slot, b) in k.row(a) {
            for (v, row) in internal.iter_mut().zip(k.val[slot].as_chunks::<3>().0) {
                for (coefficient, displacement) in row.iter().zip(disp[b]) {
                    *v += coefficient * displacement;
                }
            }
        }
        let w = weights[a] / area;
        let res = Vec3::new(internal[0], internal[1], internal[2]) - force * w;
        let lever = mesh.points[a] - mesh.points[0];
        span = span.max(lever.length());
        moment_error += lever.cross(force * w);
        if mask[a] == 0 {
            reaction += res;
            moment_error += lever.cross(res);
        } else {
            residual2 += res.length_sq();
        }
        mean += u[a] * w;
    }
    let dir = force / force.length();
    let axial_mpa = mesh
        .cells
        .iter()
        .map(|cell| {
            axial(
                &cell.map(|i| mesh.points[i]),
                &cell.map(|i| u[i]),
                [0.25; 4],
                lambda,
                mu,
                dir,
            )
        })
        .collect();
    let free_residual_n = residual2.sqrt();
    if !free_residual_n.is_finite() || free_residual_n > 1e-7 * force.length() {
        return Err(format!(
            "free-equation residual {free_residual_n} N exceeds tolerance"
        ));
    }
    let unbalanced = (force + reaction).length();
    if !unbalanced.is_finite()
        || unbalanced > 1e-7 * force.length()
        || !moment_error.length().is_finite()
        || moment_error.length() > 1e-7 * span * force.length()
    {
        return Err("applied loads and support reactions fail equilibrium".into());
    }
    Ok(ResultField {
        u,
        reaction,
        moment_error,
        mean_loaded_u: mean,
        loaded_area: area,
        volume,
        axial_mpa,
        free_residual_n,
    })
}

fn axial(x: &[Vec3; 10], u: &[Vec3; 10], l: [f64; 4], lambda: f64, mu: f64, dir: Vec3) -> f64 {
    let (g, _) = gradients(x, l);
    (0..10)
        .map(|a| lambda * u[a].dot(g[a]) + 2. * mu * dir.dot(u[a]) * dir.dot(g[a]))
        .sum()
}

// Find the natural coordinates of a point in a quadratic tetrahedron by inverting its map.
fn locate(x: &[Vec3; 10], p: Vec3) -> Option<[f64; 4]> {
    let mut l = [0.25; 4];
    let tol = 1e-11 * (1..10).map(|i| (x[i] - x[0]).length()).fold(0., f64::max);
    for _ in 0..16 {
        let mut mapped = Vec3::ZERO;
        for i in 1..4 {
            mapped += (x[i] - x[0]) * (l[i] * (2. * l[i] - 1.));
        }
        for (i, (a, b)) in EDGES.into_iter().enumerate() {
            mapped += (x[4 + i] - x[0]) * (4. * l[a] * l[b]);
        }
        let r = (p - x[0]) - mapped;
        if r.length() <= tol {
            return l.iter().all(|&w| (-1e-10..=1. + 1e-10).contains(&w)).then_some(l);
        }
        let [a, b, c] = jacobian(x, &derivatives(l));
        let j = det(a, b, c);
        if !j.is_finite() || j == 0. {
            return None;
        }
        l[1] += det(r, b, c) / j;
        l[2] += det(a, r, c) / j;
        l[3] += det(a, b, r) / j;
        l[0] = 1. - l[1] - l[2] - l[3];
    }
    None
}

/// Recover axial stress at physical sample locations in the solved mesh.
pub fn sample_axial(
    mesh: &Mesh,
    field: &ResultField,
    young: f64,
    nu: f64,
    force: Vec3,
    samples: &[Vec3],
) -> Result<Vec<f64>, String> {
    let mu = young / (2. * (1. + nu));
    let lambda = 2. * mu * nu / (1. - 2. * nu);
    let dir = force / force.length();
    samples
        .iter()
        .map(|&p| {
            mesh.cells
                .iter()
                .find_map(|cell| {
                    let x = cell.map(|i| mesh.points[i]);
                    let l = locate(&x, p)?;
                    Some(axial(&x, &cell.map(|i| field.u[i]), l, lambda, mu, dir))
                })
                .ok_or_else(|| format!("no cell contains stress sample {p:?}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unit_tet() -> [Vec3; 10] {
        let mut x = [Vec3::ZERO; 10];
        x[..4].copy_from_slice(&[Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z]);
        for (i, (a, b)) in EDGES.into_iter().enumerate() {
            x[4 + i] = (x[a] + x[b]) * 0.5;
        }
        x
    }
    #[test]
    fn jacobian_rejects_an_inversion_near_a_corner_missed_by_quadrature() {
        let mut x = unit_tet();
        assert!(positive_volume(&x).is_some());
        x[4] = Vec3::X * 0.23;
        let small = (5. - 5_f64.sqrt()) / 20.;
        for q in 0..4 {
            let mut l = [small; 4];
            l[q] = 1. - 3. * small;
            assert!(gradients(&x, l).1 > 0.);
        }
        assert!(positive_volume(&x).is_none());
    }
    #[test]
    fn strain_recovery_is_exact_for_affine_fields_on_a_curved_tet() {
        let mut x = unit_tet();
        x[4].y -= 0.08;
        assert!(positive_volume(&x).is_some());
        let l = locate(&x, Vec3::new(0.2, 0.3, 0.2)).unwrap();
        let u = x.map(|v| Vec3::new(2. * v.x + v.y, 3. * v.y, 4. * v.z));
        assert!((axial(&x, &u, l, 2., 3., Vec3::X) - 30.).abs() < 1e-12);
        let rigid = x.map(|v| Vec3::Y.cross(v) + Vec3::X);
        assert!(axial(&x, &rigid, l, 2., 3., Vec3::X).abs() < 1e-12);
        assert!(locate(&x, Vec3::new(1., 1., 1.)).is_none());
    }
}

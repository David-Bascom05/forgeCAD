//! Small-strain, isotropic Tet10 elasticity. Lengths in mm, forces in N, stresses in MPa.
mod restraints;
mod tied;
use forge_math::Vec3;
use forge_thermo::sparse::{Blocks, solve_fixed};

/// VTK quadratic tetrahedron edge order.
pub const EDGES: [(usize, usize); 6] = [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)];
const DL: [Vec3; 4] = [Vec3::new(-1., -1., -1.), Vec3::X, Vec3::Y, Vec3::Z];

pub struct Mesh {
    pub points: Vec<Vec3>,
    pub cells: Vec<[usize; 10]>,
    pub fixed: Vec<usize>,
    /// Six-node boundary triangles, corners first. Pressure requires outward winding.
    /// The total-force path uses affine planar facets.
    pub loaded: Vec<[usize; 6]>,
}

pub struct ResultField {
    pub u: Vec<Vec3>,
    pub reaction: Vec3,
    /// Sum of support and load moments about the first mesh node (N mm).
    pub moment_error: Vec3,
    pub loaded_area: f64,
    pub volume: f64,
    /// Pressure work divided by pressure times loaded area (positive into the solid).
    pub mean_inward_mm: f64,
    /// Centre stress in global coordinates: xx, yy, zz, xy, yz, zx.
    pub stress: Vec<[f64; 6]>,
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
    if !force.length().is_finite() || force.length() == 0. {
        return Err("invalid total force".into());
    }
    let mut free = vec![7; mesh.points.len()];
    for &i in &mesh.fixed {
        *free.get_mut(i).ok_or("invalid fixed node")? = 0;
    }
    solve_loaded(mesh, young, nu, &free, &[], Load::Force(force))
}

/// Positive pressure acts into the material. Each six-node facet must wind outward.
/// The three low bits of each node mask select its free world-coordinate translations.
pub fn solve_pressure(
    mesh: &Mesh,
    young: f64,
    nu: f64,
    free: &[u8],
    pressure: f64,
    tied_z: &[usize],
) -> Result<ResultField, String> {
    if !pressure.is_finite() || pressure <= 0. {
        return Err("pressure must be positive and finite".into());
    }
    solve_loaded(mesh, young, nu, free, tied_z, Load::Pressure(pressure))
}

#[derive(Clone, Copy)]
enum Load {
    Force(Vec3),
    Pressure(f64),
}

// Six-point degree-four triangle rule. N_i (dx/ds × dx/dt) is quartic on a Tri6.
// Weights sum to 1/2, the reference triangle area.
fn pressure_face(x: [Vec3; 6], p: f64) -> (f64, [f64; 6], [Vec3; 6]) {
    let mut area = 0.;
    let mut weights = [0.; 6];
    let mut loads = [Vec3::ZERO; 6];
    for (a, w) in [
        (0.445948490915965, 0.111690794839005),
        (0.091576213509771, 0.054975871827661),
    ] {
        for i in 0..3 {
            let mut l = [a; 3];
            l[i] = 1. - 2. * a;
            let dl = [[-1., -1.], [1., 0.], [0., 1.]];
            let mut shape = [0.; 6];
            let mut d = [[0.; 2]; 6];
            for j in 0..3 {
                shape[j] = l[j] * (2. * l[j] - 1.);
                d[j] = dl[j].map(|v| v * (4. * l[j] - 1.));
                let k = (j + 1) % 3;
                shape[3 + j] = 4. * l[j] * l[k];
                d[3 + j] = std::array::from_fn(|c| 4. * (dl[j][c] * l[k] + dl[k][c] * l[j]));
            }
            let tangent = |c: usize| (1..6).fold(Vec3::ZERO, |v, j| v + (x[j] - x[0]) * d[j][c]);
            let da = tangent(0).cross(tangent(1)) * w;
            area += da.length();
            for j in 0..6 {
                weights[j] += shape[j] * da.length();
                loads[j] -= da * (p * shape[j]);
            }
        }
    }
    (area, weights, loads)
}

fn solve_loaded(
    mesh: &Mesh,
    young: f64,
    nu: f64,
    mask: &[u8],
    tied_z: &[usize],
    load: Load,
) -> Result<ResultField, String> {
    let n = mesh.points.len();
    if !(young.is_finite() && young > 0. && nu > -1. && nu < 0.5)
        || mesh.cells.is_empty()
        || mesh.loaded.is_empty()
        || mask.len() != n
        || mask.iter().all(|&m| m == 7)
        || mask.iter().any(|&m| m > 7)
        || mesh
            .cells
            .iter()
            .flatten()
            .chain(mesh.loaded.iter().flatten())
            .any(|&a| a >= n)
    {
        return Err("invalid material, domain, boundary or node reference".into());
    }
    let mut tied = vec![false; n];
    for &node in tied_z {
        if node >= n || mask[node] & 4 == 0 {
            return Err("coupled Z coordinates must be free before tying".into());
        }
        tied[node] = true;
    }
    restraints::check(mesh, mask, tied_z)?;
    let mu = young / (2. * (1. + nu));
    let lambda = 2. * mu * nu / (1. - 2. * nu);
    let mut weights = vec![0.; n];
    let mut area = 0.;
    let mut nodal = vec![Vec3::ZERO; n];
    for &face in &mesh.loaded {
        let x = face.map(|i| mesh.points[i]);
        match load {
            Load::Force(_) => {
                let ar = (x[1] - x[0]).cross(x[2] - x[0]).length() * 0.5;
                area += ar;
                for &i in &face[3..] {
                    weights[i] += ar / 3.;
                }
            }
            Load::Pressure(p) => {
                let (ar, w, f) = pressure_face(x, p);
                area += ar;
                for (j, i) in face.into_iter().enumerate() {
                    weights[i] += w[j];
                    nodal[i] += f[j];
                }
            }
        }
    }
    if !area.is_finite() || area <= 0. {
        return Err("invalid loaded area".into());
    }
    let scale = match load {
        Load::Force(f) => {
            for (v, w) in nodal.iter_mut().zip(&weights) {
                *v = f * (*w / area);
            }
            f.length()
        }
        Load::Pressure(p) => p * area,
    };
    let groups: Vec<_> = mesh.cells.iter().map(|t| t.as_slice()).collect();
    let mut k = Blocks::new(n, &groups);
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
    let xy = mesh.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
    let loads = nodal.iter().map(|v| [v.x, v.y, v.z]).collect::<Vec<_>>();
    let disp = if tied_z.is_empty() {
        solve_fixed(&k, &xy, mask, &loads)
    } else {
        tied::solve(&k, &xy, mask, &loads, &tied)
    }
    .ok_or("stiffness is not positive definite; check restraints and mesh")?;
    let mut tie_balance = 0.;
    let u: Vec<_> = disp.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    let mut reaction = Vec3::ZERO;
    let mut moment_error = Vec3::ZERO;
    let mut span: f64 = 0.;
    let mut residual2 = 0.;
    let mut work = 0.;
    let mut applied = Vec3::ZERO;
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
        let res = Vec3::new(internal[0], internal[1], internal[2]) - nodal[a];
        let lever = mesh.points[a] - mesh.points[0];
        span = span.max(lever.length());
        applied += nodal[a];
        work += u[a].dot(nodal[a]);
        moment_error += lever.cross(nodal[a]);
        let supported = Vec3::new(
            if mask[a] & 1 == 0 { res.x } else { 0. },
            if mask[a] & 2 == 0 { res.y } else { 0. },
            if mask[a] & 4 == 0 { res.z } else { 0. },
        );
        reaction += supported;
        moment_error += lever.cross(supported);
        let mut free_res = res - supported;
        if tied[a] {
            tie_balance += res.z;
            moment_error += lever.cross(Vec3::Z * res.z);
            free_res.z = 0.;
        }
        residual2 += free_res.length_sq();
        mean += u[a] * w;
    }
    let mut axial_mpa = Vec::new();
    let mut stress = Vec::new();
    for cell in &mesh.cells {
        let x = cell.map(|i| mesh.points[i]);
        let u = cell.map(|i| u[i]);
        let l = [0.25; 4];
        match load {
            Load::Force(f) => axial_mpa.push(axial(&x, &u, l, lambda, mu, f / f.length())),
            Load::Pressure(_) => stress.push(tensor(&x, &u, l, lambda, mu)),
        }
    }
    let free_residual_n = (residual2 + tie_balance * tie_balance).sqrt();
    if !free_residual_n.is_finite() || free_residual_n > 1e-7 * scale {
        return Err(format!(
            "free-equation residual {free_residual_n} N exceeds tolerance"
        ));
    }
    let unbalanced = (applied + reaction).length();
    if !unbalanced.is_finite()
        || unbalanced > 1e-7 * scale
        || !moment_error.length().is_finite()
        || moment_error.length() > 1e-7 * span * scale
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
        mean_inward_mm: work / scale,
        stress,
        axial_mpa,
        free_residual_n,
    })
}

fn tensor(x: &[Vec3; 10], u: &[Vec3; 10], l: [f64; 4], lambda: f64, mu: f64) -> [f64; 6] {
    let (g, _) = gradients(x, l);
    let grad: [Vec3; 3] = std::array::from_fn(|i| (0..10).fold(Vec3::ZERO, |sum, a| sum + g[a] * u[a][i]));
    let hydro = lambda * (grad[0].x + grad[1].y + grad[2].z);
    [
        hydro + 2. * mu * grad[0].x,
        hydro + 2. * mu * grad[1].y,
        hydro + 2. * mu * grad[2].z,
        mu * (grad[0].y + grad[1].x),
        mu * (grad[1].z + grad[2].y),
        mu * (grad[2].x + grad[0].z),
    ]
}

/// Arithmetic mean of incident elements' displacement-gradient stresses at each node.
/// This is a recovered visualization field for a single homogeneous material.
pub fn recovered_stress(mesh: &Mesh, field: &ResultField, young: f64, nu: f64) -> Vec<[f64; 6]> {
    let mu = young / (2. * (1. + nu));
    let lambda = 2. * mu * nu / (1. - 2. * nu);
    let mut sum = vec![[0.; 6]; mesh.points.len()];
    let mut count = vec![0; sum.len()];
    for cell in &mesh.cells {
        let x = cell.map(|a| mesh.points[a]);
        let u = cell.map(|a| field.u[a]);
        for (j, &node) in cell.iter().enumerate() {
            let mut l = [0.; 4];
            if j < 4 {
                l[j] = 1.;
            } else {
                let (a, b) = EDGES[j - 4];
                l[a] = 0.5;
                l[b] = 0.5;
            }
            for (v, s) in sum[node].iter_mut().zip(tensor(&x, &u, l, lambda, mu)) {
                *v += s;
            }
            count[node] += 1;
        }
    }
    for (s, n) in sum.iter_mut().zip(count) {
        for v in s {
            *v /= f64::from(n);
        }
    }
    sum
}

/// Interpolate stress at a physical location using the local element displacement gradient.
pub fn sample_stress(
    mesh: &Mesh,
    field: &ResultField,
    young: f64,
    nu: f64,
    p: Vec3,
) -> Result<[f64; 6], String> {
    let mu = young / (2. * (1. + nu));
    let lambda = 2. * mu * nu / (1. - 2. * nu);
    mesh.cells
        .iter()
        .find_map(|c| {
            let x = c.map(|i| mesh.points[i]);
            let l = locate(&x, p)?;
            Some(tensor(&x, &c.map(|i| field.u[i]), l, lambda, mu))
        })
        .ok_or_else(|| format!("no cell contains stress sample {p:?}"))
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
    fn disconnected_and_collinear_supports_leave_rigid_modes() {
        let mut points = unit_tet().to_vec();
        points.extend(unit_tet().map(|x| x + Vec3::X * 3.));
        let mesh = Mesh {
            points,
            cells: vec![std::array::from_fn(|i| i), std::array::from_fn(|i| i + 10)],
            fixed: vec![],
            loaded: vec![],
        };
        let mut free = vec![7; 20];
        for i in [0, 1, 2] {
            free[i] = 0;
        }
        assert!(
            restraints::check(&mesh, &free, &[])
                .unwrap_err()
                .contains("6 independent")
        );
        for i in [10, 11, 14] {
            free[i] = 0;
        }
        assert!(
            restraints::check(&mesh, &free, &[])
                .unwrap_err()
                .contains("1 independent")
        );
        // Two free Z coordinates at different Y remove the remaining X rotation.
        restraints::check(&mesh, &free, &[12, 13]).unwrap();
        free[12] = 3; // Constrain Z at a point off the line through 10 and 11.
        restraints::check(&mesh, &free, &[]).unwrap();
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

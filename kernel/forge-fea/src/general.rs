//! A general linear static Tet10 problem. It takes prescribed (possibly nonzero) displacement
//! components, assembled nodal forces and an optional isotropic initial (thermal) strain. It
//! reports displacement, nodal reactions and the free-equation residual.
//!
//! This path exists for verification against analytic solutions and other solvers: patch tests,
//! manufactured solutions, Lamé, Kirsch and the NAFEMS benchmarks. The load helpers integrate
//! spatially varying tractions and body forces with a collapsed Gauss product rule of selectable
//! order, so a manufactured load is not limited by the stiffness rule. The thermal load uses the
//! same four-point rule as the stiffness, as CalculiX does for C3D10.
use crate::{
    EDGES, assemble_stiffness, derivatives, gradients, lame, offsets, physical_gradients, stiffness_blocks,
};
use forge_math::Vec3;
use forge_thermo::sparse::{Blocks, FixedPlan};

/// Displacement components held at given values: `None` leaves a component free.
pub type Prescribed = [Option<f64>; 3];

pub struct Problem<'a> {
    pub points: &'a [Vec3],
    pub cells: &'a [[usize; 10]],
    pub young: f64,
    pub nu: f64,
    pub prescribed: &'a [Prescribed],
    /// Consistent nodal forces (N), one per node.
    pub nodal_force: &'a [Vec3],
    /// Optional isotropic initial strain per node (for example α ΔT), interpolated by the
    /// element's quadratic shape functions.
    pub initial_strain: Option<&'a [f64]>,
}

pub struct Solution {
    pub u: Vec<Vec3>,
    /// K u - f (+ thermal) at each node; nonzero only in prescribed components up to round-off.
    pub reaction: Vec<Vec3>,
    pub free_residual_n: f64,
    pub volume: f64,
    /// Free equations solved.
    pub dofs: usize,
}

/// Quadratic shape functions at barycentric coordinates `l`, in VTK Tet10 order.
pub fn shape(l: [f64; 4]) -> [f64; 10] {
    let mut n = [0.; 10];
    for i in 0..4 {
        n[i] = l[i] * (2. * l[i] - 1.);
    }
    for (e, (a, b)) in EDGES.into_iter().enumerate() {
        n[4 + e] = 4. * l[a] * l[b];
    }
    n
}

/// The physical point at barycentric coordinates `l`.
pub fn map(x: &[Vec3; 10], l: [f64; 4]) -> Vec3 {
    shape(l).iter().zip(x).fold(Vec3::ZERO, |p, (&n, &q)| p + q * n)
}

/// Gauss–Legendre points and weights on [0, 1], computed by Newton iteration on P_n.
pub fn gauss_legendre(n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let mut x = forge_math::dmath::cos(std::f64::consts::PI * (i as f64 + 0.75) / (n as f64 + 0.5));
            let mut dp = 1.;
            for _ in 0..100 {
                let (mut p0, mut p1) = (1., x);
                for k in 2..=n {
                    let p2 = ((2 * k - 1) as f64 * x * p1 - (k - 1) as f64 * p0) / k as f64;
                    p0 = p1;
                    p1 = p2;
                }
                let p = if n == 0 { 1. } else { p1 };
                dp = n as f64 * (x * p - p0) / (x * x - 1.);
                let dx = p / dp;
                x -= dx;
                if dx.abs() < 1e-16 {
                    break;
                }
            }
            let w = 2. / ((1. - x * x) * dp * dp);
            ((1. - x) / 2., w / 2.)
        })
        .collect()
}

/// Collapsed (Duffy) product rule on the reference tetrahedron: barycentric points and weights
/// summing to 1/6. With `n` points per direction it is exact for polynomials of degree 2n - 3.
pub fn tet_rule(n: usize) -> Vec<([f64; 4], f64)> {
    let g = gauss_legendre(n);
    let mut out = Vec::with_capacity(n * n * n);
    for &(a, wa) in &g {
        for &(b, wb) in &g {
            for &(c, wc) in &g {
                let x = a;
                let y = b * (1. - a);
                let z = c * (1. - a) * (1. - b);
                let w = wa * wb * wc * (1. - a) * (1. - a) * (1. - b);
                out.push(([1. - x - y - z, x, y, z], w));
            }
        }
    }
    out
}

/// Collapsed product rule on the reference triangle: (λ0, λ1, λ2) and weights summing to 1/2.
pub fn tri_rule(n: usize) -> Vec<([f64; 3], f64)> {
    let g = gauss_legendre(n);
    let mut out = Vec::with_capacity(n * n);
    for &(a, wa) in &g {
        for &(b, wb) in &g {
            let s = a;
            let t = b * (1. - a);
            out.push(([1. - s - t, s, t], wa * wb * (1. - a)));
        }
    }
    out
}

fn tri6(l: [f64; 3]) -> ([f64; 6], [[f64; 2]; 6]) {
    let dl = [[-1., -1.], [1., 0.], [0., 1.]];
    let mut n = [0.; 6];
    let mut d = [[0.; 2]; 6];
    for j in 0..3 {
        n[j] = l[j] * (2. * l[j] - 1.);
        d[j] = dl[j].map(|v| v * (4. * l[j] - 1.));
        let k = (j + 1) % 3;
        n[3 + j] = 4. * l[j] * l[k];
        d[3 + j] = std::array::from_fn(|c| 4. * (dl[j][c] * l[k] + dl[k][c] * l[j]));
    }
    (n, d)
}

/// Add the consistent nodal forces of a traction `t(x, n)` (force per area, `n` the face's unit
/// normal by the corner winding) over six-node faces (corners first, then midsides 01, 12, 20).
/// Returns the integrated area.
pub fn add_traction(
    points: &[Vec3],
    faces: &[[usize; 6]],
    order: usize,
    t: impl Fn(Vec3, Vec3) -> Vec3,
    out: &mut [Vec3],
) -> f64 {
    let rule = tri_rule(order);
    let mut area = 0.;
    for face in faces {
        let x = face.map(|i| points[i]);
        for &(l, w) in &rule {
            let (n, d) = tri6(l);
            let tangent = |c: usize| (1..6).fold(Vec3::ZERO, |v, j| v + (x[j] - x[0]) * d[j][c]);
            let da = tangent(0).cross(tangent(1));
            let len = da.length();
            let p = n.iter().zip(&x).fold(Vec3::ZERO, |p, (&s, &q)| p + q * s);
            let f = t(p, da / len) * (len * w);
            area += len * w;
            for (j, &i) in face.iter().enumerate() {
                out[i] += f * n[j];
            }
        }
    }
    area
}

/// Add the consistent nodal forces of a body force `b(x)` (force per volume).
pub fn add_body_force(
    points: &[Vec3],
    cells: &[[usize; 10]],
    order: usize,
    b: impl Fn(Vec3) -> Vec3,
    out: &mut [Vec3],
) {
    let rule = tet_rule(order);
    for cell in cells {
        let x = cell.map(|i| points[i]);
        let delta = offsets(&x);
        for &(l, w) in &rule {
            let (_, j) = physical_gradients(&delta, &derivatives(l));
            let n = shape(l);
            let f = b(map(&x, l)) * (j * w);
            for (a, &i) in cell.iter().enumerate() {
                out[i] += f * n[a];
            }
        }
    }
}

/// The four-point (degree two) rule used for stiffness and thermal loads.
pub fn stiffness_points() -> [[f64; 4]; 4] {
    let small = (5. - 5_f64.sqrt()) / 20.;
    std::array::from_fn(|i| {
        let mut l = [small; 4];
        l[i] = 1. - 3. * small;
        l
    })
}

/// Stress (xx, yy, zz, xy, yz, zx) at barycentric `l` of one cell, less an isotropic initial
/// strain `e0` at that point.
pub fn stress(x: &[Vec3; 10], u: &[Vec3; 10], l: [f64; 4], young: f64, nu: f64, e0: f64) -> [f64; 6] {
    let (lambda, mu) = lame(young, nu).unwrap_or((f64::NAN, f64::NAN));
    let mut s = crate::tensor(x, u, l, lambda, mu);
    let thermal = (3. * lambda + 2. * mu) * e0;
    for v in &mut s[..3] {
        *v -= thermal;
    }
    s
}

/// Displacement gradient ∂u_i/∂x_j at `l`.
pub fn displacement_gradient(x: &[Vec3; 10], u: &[Vec3; 10], l: [f64; 4]) -> [[f64; 3]; 3] {
    let (g, _) = gradients(x, l);
    let mut h = [[0.; 3]; 3];
    for a in 0..10 {
        let ua = [u[a].x, u[a].y, u[a].z];
        let ga = [g[a].x, g[a].y, g[a].z];
        for i in 0..3 {
            for j in 0..3 {
                h[i][j] += ua[i] * ga[j];
            }
        }
    }
    h
}

/// The Jacobian determinant at `l` (six times the local volume ratio).
pub fn jacobian_det(x: &[Vec3; 10], l: [f64; 4]) -> f64 {
    physical_gradients(&offsets(x), &derivatives(l)).1
}

/// How the linear system is solved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// A sparse Cholesky factor of the whole stiffness.
    Direct,
    /// Conjugate gradients with the p-multigrid preconditioner ([`crate::pmg`]).
    Iterative,
    /// [`Method::Iterative`] with the linear level always by algebraic multigrid, whatever its
    /// size: for checking that path on small problems.
    IterativeAmg,
    /// Direct up to [`ITERATIVE_ABOVE`] free unknowns, iterative past it.
    Automatic,
}

/// Past this many free unknowns the automatic choice solves iteratively.
pub const ITERATIVE_ABOVE: usize = 60_000;

/// How a model with `unknowns` free unknowns solves, in words for a person: past
/// [`ITERATIVE_ABOVE`] (and with no tied nodes) by conjugate gradients, else by a factor.
pub fn solve_method(unknowns: usize, tied: bool) -> &'static str {
    if unknowns > ITERATIVE_ABOVE && !tied {
        "iteratively (p-multigrid CG)"
    } else {
        "directly (sparse Cholesky)"
    }
}

/// Assemble, constrain and solve. Prescribed values enter as K_fp u_p moved to the right side;
/// reactions come from the original assembled equations.
pub fn solve(p: &Problem) -> Result<Solution, String> {
    solve_with(p, Method::Automatic).map(|(s, _)| s)
}

/// [`solve`], choosing how, and saying how the iterative solve went when it ran.
pub fn solve_with(p: &Problem, method: Method) -> Result<(Solution, Option<crate::pmg::Stats>), String> {
    let n = p.points.len();
    if p.prescribed.len() != n || p.nodal_force.len() != n || p.initial_strain.is_some_and(|e| e.len() != n) {
        return Err("problem arrays must have one entry per node".into());
    }
    if p.cells.is_empty() || p.cells.iter().flatten().any(|&a| a >= n) {
        return Err("invalid cell node reference".into());
    }
    let (lambda, mu) = lame(p.young, p.nu)?;
    let mesh = crate::Mesh {
        points: p.points.to_vec(),
        cells: p.cells.to_vec(),
        fixed: Vec::new(),
        loaded: Vec::new(),
    };
    let mut k = stiffness_blocks(&mesh);
    let volume = assemble_stiffness(&mesh, &mut k, lambda, mu, None)?;
    let mut free = vec![7_u8; n];
    let mut up = vec![[0.; 3]; n];
    for (a, pr) in p.prescribed.iter().enumerate() {
        for c in 0..3 {
            if let Some(v) = pr[c] {
                if !v.is_finite() {
                    return Err(format!("node {a}: nonfinite prescribed displacement"));
                }
                free[a] &= !(1 << c);
                up[a][c] = v;
            }
        }
    }
    if free.iter().all(|&m| m == 7) {
        return Err("no displacement is prescribed".into());
    }
    let mut f = p.nodal_force.iter().map(|v| [v.x, v.y, v.z]).collect::<Vec<_>>();
    if let Some(e0) = p.initial_strain {
        let scale = 3. * lambda + 2. * mu;
        for cell in p.cells {
            let x = cell.map(|i| p.points[i]);
            for l in stiffness_points() {
                let (g, j) = gradients(&x, l);
                let n = shape(l);
                let e = n.iter().zip(cell).map(|(s, &i)| s * e0[i]).sum::<f64>();
                let w = scale * e * j / 24.;
                for (a, &i) in cell.iter().enumerate() {
                    f[i][0] += w * g[a].x;
                    f[i][1] += w * g[a].y;
                    f[i][2] += w * g[a].z;
                }
            }
        }
    }
    let ku = |v: &[[f64; 3]], a: usize| {
        let mut out = [0.; 3];
        for (slot, b) in k.row(a) {
            for (o, row) in out.iter_mut().zip(k.val[slot].as_chunks::<3>().0) {
                for (c, d) in row.iter().zip(v[b]) {
                    *o += c * d;
                }
            }
        }
        out
    };
    let rhs = (0..n)
        .map(|a| {
            let kp = ku(&up, a);
            std::array::from_fn(|c| f[a][c] - kp[c])
        })
        .collect::<Vec<[f64; 3]>>();
    let xyz = p.points.iter().map(|q| [q.x, q.y, q.z]).collect::<Vec<_>>();
    let unknowns = free.iter().map(|m| m.count_ones() as usize).sum::<usize>();
    let iterative = match method {
        Method::Direct => false,
        Method::Iterative | Method::IterativeAmg => true,
        Method::Automatic => unknowns > ITERATIVE_ABOVE,
    };
    let mut stats = None;
    let mut disp = if iterative {
        let amg_above = if method == Method::IterativeAmg {
            0
        } else {
            crate::pmg::AMG_ABOVE
        };
        let pmg = crate::pmg::Pmg::new(&k, p.cells, &xyz, &free, amg_above).ok_or(
            "the iterative solver needs a conforming Tet10 mesh with a positive-definite linear level",
        )?;
        let (x, s) = pmg.solve(&k, &rhs)?;
        stats = Some(s);
        x
    } else {
        direct(&k, &xyz, &free, &rhs)?
    };
    for (d, u) in disp.iter_mut().zip(&up) {
        for c in 0..3 {
            d[c] += u[c];
        }
    }
    let mut reaction = vec![Vec3::ZERO; n];
    let mut residual2 = 0.;
    let mut scale2 = 0.;
    for a in 0..n {
        let r = ku(&disp, a);
        let res = [r[0] - f[a][0], r[1] - f[a][1], r[2] - f[a][2]];
        for c in 0..3 {
            scale2 += f[a][c] * f[a][c] + r[c] * r[c];
            if free[a] & (1 << c) != 0 {
                residual2 += res[c] * res[c];
            }
        }
        let held = |c: usize| if free[a] & (1 << c) == 0 { res[c] } else { 0. };
        reaction[a] = Vec3::new(held(0), held(1), held(2));
    }
    let free_residual_n = residual2.sqrt();
    if !free_residual_n.is_finite() || free_residual_n > 1e-8 * scale2.sqrt().max(f64::MIN_POSITIVE) {
        return Err(format!(
            "free-equation residual {free_residual_n} N exceeds tolerance"
        ));
    }
    Ok((
        Solution {
            u: disp.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect(),
            reaction,
            free_residual_n,
            volume,
            dofs: free.iter().map(|m| m.count_ones() as usize).sum(),
        },
        stats,
    ))
}

/// The whole stiffness factored. An allocation refusal (a wasm32 heap, say) says so, with the
/// size, rather than passing for an unrestrained or singular matrix.
fn direct(k: &Blocks, xyz: &[[f64; 3]], free: &[u8], rhs: &[[f64; 3]]) -> Result<Vec<[f64; 3]>, String> {
    let plan = FixedPlan::spatial(k, xyz, free).ok_or(crate::BAD_FACTOR)?;
    let bytes = plan.numeric_panel_bytes();
    let factor = plan
        .try_factor(k)
        .map_err(|err| format!("could not allocate sparse factor storage ({bytes}-byte panel): {err}"))?
        .ok_or(crate::BAD_FACTOR)?;
    factor.solve(rhs).ok_or_else(|| crate::BAD_FACTOR.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_math::ipow::Powi;

    #[test]
    fn rules_integrate_monomials() {
        // ∫ x^a y^b z^c over the unit tetrahedron = a! b! c! / (a + b + c + 3)!
        let fact = |n: u32| (1..=n).map(f64::from).product::<f64>();
        let rule = tet_rule(4);
        for (a, b, c) in [(0, 0, 0), (1, 0, 0), (2, 1, 0), (2, 2, 1), (3, 1, 1)] {
            let got: f64 = rule
                .iter()
                .map(|(l, w)| w * l[1].ipow(a) * l[2].ipow(b) * l[3].ipow(c))
                .sum();
            let want = fact(a as u32) * fact(b as u32) * fact(c as u32) / fact((a + b + c + 3) as u32);
            assert!((got - want).abs() < 1e-15, "{a}{b}{c}: {got} {want}");
        }
        let tri = tri_rule(3);
        let got: f64 = tri.iter().map(|(l, w)| w * l[1] * l[1] * l[2]).sum();
        assert!((got - 2. / 120.).abs() < 1e-16);
    }
}

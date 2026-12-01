//! Small-strain, isotropic Tet10 elasticity. Lengths in mm, forces in N, stresses in MPa.
mod amg;
mod bond;
pub mod general;
pub mod pmg;
pub use bond::{BondedPair, bonded_pair};
mod inspection;
mod surface_clearance;
pub use inspection::{TetFace, TetInspection, TetQuality, cell_faces, inspect_tets, split_tet};
pub use surface_clearance::check_surface_clearance;
mod restraints;
mod tied;
mod volume_fill;
use forge_math::Vec3;
use forge_thermo::sparse::{Blocks, FixedFactor, FixedPlan};
use std::sync::{Arc, OnceLock};
pub use volume_fill::{
    BoundaryFacet, BoundarySource, BoundaryVertex, Place, VolumeFill, fill_boundary, fill_cad_boundary,
    fill_cad_boundary_placed, fill_labeled_boundary,
};

/// VTK quadratic tetrahedron edge order.
pub const EDGES: [(usize, usize); 6] = [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)];
const DL: [Vec3; 4] = [Vec3::new(-1., -1., -1.), Vec3::X, Vec3::Y, Vec3::Z];

pub struct Mesh {
    pub points: Vec<Vec3>,
    pub cells: Vec<[usize; 10]>,
    pub fixed: Vec<usize>,
    /// Six-node boundary triangles, corners first. Pressure requires outward winding.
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
    /// How the iterative solve went; none when the whole stiffness was factored.
    pub iterative: Option<pmg::Stats>,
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

fn offsets(x: &[Vec3; 10]) -> [Vec3; 10] {
    x.map(|p| p - x[0])
}

fn jacobian(delta: &[Vec3; 10], d: &[Vec3; 10]) -> [Vec3; 3] {
    std::array::from_fn(|i| (1..10).fold(Vec3::ZERO, |v, a| v + delta[a] * d[a][i]))
}

fn rules(small: f64, large: f64) -> [[Vec3; 10]; 4] {
    std::array::from_fn(|i| {
        let mut l = [small; 4];
        l[i] = large;
        derivatives(l)
    })
}

fn det(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    a.dot(b.cross(c))
}

/// Certify a positive Jacobian throughout a quadratic tetrahedron and return its volume in mm³.
pub fn positive_volume(x: &[Vec3; 10]) -> Option<f64> {
    certified_volume(&offsets(x), &rules(0., 1.))
}

/// J is affine in barycentric coordinates. Multilinearity expresses det(J) as a cubic
/// Bernstein polynomial; each coefficient is the symmetrized mixed-column determinant.
fn certified_volume(x: &[Vec3; 10], corners: &[[Vec3; 10]; 4]) -> Option<f64> {
    certified_jacobians(corners.each_ref().map(|d| jacobian(x, d)))
}

fn certified_jacobians(j: [[Vec3; 3]; 4]) -> Option<f64> {
    // Each ordered pair of columns supplies the same cofactors to several
    // Bernstein terms. Reuse those products without regrouping any term sums.
    let cross = j.map(|b| j.map(|c| b[1].cross(c[2])));
    let determinants = j.map(|a| cross.map(|row| row.map(|cofactor| a[0].dot(cofactor))));
    let scale = j.iter().flatten().map(|v| v.length()).fold(0., f64::max);
    let margin = 128. * f64::EPSILON * scale * scale * scale;
    let mut total = 0.;
    for a in 0..4 {
        for b in a..4 {
            for c in b..4 {
                let mut sum = 0.;
                for (i, k, m) in [(a, b, c), (a, c, b), (b, a, c), (b, c, a), (c, a, b), (c, b, a)] {
                    sum += determinants[i][k][m];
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
    physical_gradients(&offsets(x), &derivatives(l))
}

fn physical_gradients(x: &[Vec3; 10], d: &[Vec3; 10]) -> ([Vec3; 10], f64) {
    let [a, b, c] = jacobian(x, d);
    let cof = [b.cross(c), c.cross(a), a.cross(b)];
    let volume = a.dot(cof[0]);
    (
        d.map(|g| (cof[0] * g.x + cof[1] * g.y + cof[2] * g.z) / volume),
        volume,
    )
}

pub fn solve(mesh: &Mesh, young: f64, nu: f64, force: Vec3) -> Result<ResultField, String> {
    let load = Load::force(force)?;
    let validated = ValidatedModel::new(mesh, young, nu, fixed_mask(mesh)?, &[])?;
    let applied = validated.load(load)?;
    PreparedModel::factor(validated)?.recover(load, applied)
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
    let load = Load::pressure(pressure)?;
    let validated = ValidatedModel::new(mesh, young, nu, free.to_vec(), tied_z)?;
    let applied = validated.load(load)?;
    PreparedModel::factor(validated)?.recover(load, applied)
}

#[derive(Clone, Copy)]
enum Load {
    Force(Vec3),
    Pressure(f64),
}

impl Load {
    fn force(force: Vec3) -> Result<Self, String> {
        if !force.length().is_finite() || force.length() == 0. {
            return Err("invalid total force".into());
        }
        Ok(Self::Force(force))
    }

    fn pressure(pressure: f64) -> Result<Self, String> {
        if !pressure.is_finite() || pressure <= 0. {
            return Err("pressure must be positive and finite".into());
        }
        Ok(Self::Pressure(pressure))
    }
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

/// Decide 2m = a+b exactly. With |a| >= |b|, FastTwoSum gives the
/// residual of the rounded sum as b-(sum-a). If the sum overflows, its
/// operands necessarily have large like magnitudes and both halves are exact.
fn exact_midpoint(a: f64, b: f64, m: f64) -> bool {
    if a == b {
        return a.is_finite() && m == a;
    }
    if !a.is_finite() || !b.is_finite() || !m.is_finite() {
        return false;
    }
    let (a, b) = if a.abs() >= b.abs() { (a, b) } else { (b, a) };
    let sum = a + b;
    if sum.is_finite() {
        sum == m * 2. && sum - a == b
    } else {
        let (a, b) = (a * 0.5, b * 0.5);
        let sum = a + b;
        sum == m && sum - a == b
    }
}

/// True when every midside coordinate of the supplied Tri6 is the exact
/// midpoint of its two endpoints, making the isoparametric mapping affine.
pub fn affine_load_face(x: [Vec3; 6]) -> bool {
    (0..3).all(|k| (0..3).all(|i| exact_midpoint(x[k][i], x[(k + 1) % 3][i], x[k + 3][i])))
}

/// Area and integrals of the six shape functions for a uniform traction.
/// A general Tri6 can have nonzero (including negative) corner weights.
pub fn traction_weights(x: [Vec3; 6]) -> (f64, [f64; 6]) {
    if affine_load_face(x) {
        let area = (x[1] - x[0]).cross(x[2] - x[0]).length() * 0.5;
        (area, [0., 0., 0., area / 3., area / 3., area / 3.])
    } else {
        let (area, weights, _) = pressure_face(x, 0.);
        (area, weights)
    }
}

enum Factor {
    Fixed(FixedFactor),
    Tied(tied::TiedFactor),
    /// Conjugate gradients with the p-multigrid preconditioner: past
    /// [`general::ITERATIVE_ABOVE`] free unknowns with no tied nodes.
    Iterative(Box<pmg::Pmg>),
}

/// The iterative solver's levels, when this problem takes it: untied, conforming Tet10, past
/// the size where a whole-matrix factor costs more than conjugate gradients.
fn iterative(k: &Blocks, mesh: &Mesh, free: &[u8], tied: &[bool]) -> Option<Factor> {
    let unknowns = free.iter().map(|m| m.count_ones() as usize).sum::<usize>();
    if unknowns <= general::ITERATIVE_ABOVE || tied.iter().any(|&on| on) {
        return None;
    }
    let xyz = mesh.points.iter().map(|p| [p.x, p.y, p.z]).collect::<Vec<_>>();
    pmg::Pmg::new(k, &mesh.cells, &xyz, free, pmg::AMG_ABOVE).map(|p| Factor::Iterative(Box::new(p)))
}

fn fixed_mask(mesh: &Mesh) -> Result<Vec<u8>, String> {
    let mut mask = vec![7; mesh.points.len()];
    for &i in &mesh.fixed {
        *mask.get_mut(i).ok_or("invalid fixed node")? = 0;
    }
    Ok(mask)
}

struct Weights {
    area: f64,
    nodal: Vec<f64>,
}

struct AppliedLoad {
    weights: Arc<Weights>,
    nodal: Vec<Vec3>,
    scale: f64,
}

struct ValidatedModel<'mesh> {
    mesh: &'mesh Mesh,
    mask: Vec<u8>,
    tied: Vec<bool>,
    lambda: f64,
    mu: f64,
    force_weights: OnceLock<Arc<Weights>>,
}

fn lame(young: f64, nu: f64) -> Result<(f64, f64), String> {
    if !(young.is_finite() && young > 0. && nu > -1. && nu < 0.5) {
        return Err("invalid material, domain, boundary or node reference".into());
    }
    let mu = young / (2. * (1. + nu));
    let lambda = 2. * mu * nu / (1. - 2. * nu);
    Ok((lambda, mu))
}

impl<'mesh> ValidatedModel<'mesh> {
    fn new(mesh: &'mesh Mesh, young: f64, nu: f64, mask: Vec<u8>, tied_z: &[usize]) -> Result<Self, String> {
        let (lambda, mu) = lame(young, nu)?;
        let n = mesh.points.len();
        if mesh.cells.is_empty()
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
        restraints::check(mesh, &mask, tied_z)?;
        Ok(Self {
            mesh,
            mask,
            tied,
            lambda,
            mu,
            force_weights: OnceLock::new(),
        })
    }

    fn load(&self, load: Load) -> Result<AppliedLoad, String> {
        let mut nodal = vec![Vec3::ZERO; self.mesh.points.len()];
        let (weights, scale) = match load {
            Load::Force(force) => {
                let weights = self.force_weights.get_or_init(|| {
                    let mut weights = Weights {
                        area: 0.,
                        nodal: vec![0.; self.mesh.points.len()],
                    };
                    for face in &self.mesh.loaded {
                        let x = face.map(|i| self.mesh.points[i]);
                        let (area, contributions) = traction_weights(x);
                        weights.area += area;
                        for (&i, w) in face.iter().zip(contributions) {
                            weights.nodal[i] += w;
                        }
                    }
                    Arc::new(weights)
                });
                check_area(weights.area)?;
                for (v, &w) in nodal.iter_mut().zip(&weights.nodal) {
                    *v = force * (w / weights.area);
                }
                (Arc::clone(weights), force.length())
            }
            Load::Pressure(pressure) => {
                let mut weights = Weights {
                    area: 0.,
                    nodal: vec![0.; self.mesh.points.len()],
                };
                for face in &self.mesh.loaded {
                    let x = face.map(|i| self.mesh.points[i]);
                    let (area, w, f) = pressure_face(x, pressure);
                    weights.area += area;
                    for (j, &i) in face.iter().enumerate() {
                        weights.nodal[i] += w[j];
                        nodal[i] += f[j];
                    }
                }
                check_area(weights.area)?;
                let scale = pressure * weights.area;
                (Arc::new(weights), scale)
            }
        };
        if !scale.is_finite() || scale <= 0. {
            return Err("load magnitude or pressure times area is out of range".into());
        }
        Ok(AppliedLoad {
            weights,
            nodal,
            scale,
        })
    }
}

fn check_area(area: f64) -> Result<(), String> {
    if !area.is_finite() || area <= 0. {
        return Err("invalid loaded area".into());
    }
    Ok(())
}

/// Prepared linear Tet10 system for repeated loads on the same boundary.
/// The mesh (including load facets) is borrowed for the lifetime of the factor.
/// Material and restraints are fixed at preparation.
pub struct PreparedModel<'mesh> {
    domain: ValidatedModel<'mesh>,
    k: Blocks,
    factor: Factor,
    volume: f64,
}

impl<'mesh> PreparedModel<'mesh> {
    /// Restrain all three translations at the nodes in `mesh.fixed`.
    pub fn new(mesh: &'mesh Mesh, young: f64, nu: f64) -> Result<Self, String> {
        Self::factor(ValidatedModel::new(mesh, young, nu, fixed_mask(mesh)?, &[])?)
    }

    /// Set free coordinate bits per node and optionally tie a group of free Z coordinates.
    pub fn with_restraints(
        mesh: &'mesh Mesh,
        young: f64,
        nu: f64,
        free: &[u8],
        tied_z: &[usize],
    ) -> Result<Self, String> {
        Self::factor(ValidatedModel::new(mesh, young, nu, free.to_vec(), tied_z)?)
    }

    /// Apply a new total force distributed over the prepared boundary.
    pub fn solve_force(&self, force: Vec3) -> Result<ResultField, String> {
        let load = Load::force(force)?;
        self.recover(load, self.domain.load(load)?)
    }

    /// Apply a new positive inward pressure over the prepared outward-wound boundary.
    pub fn solve_pressure(&self, pressure: f64) -> Result<ResultField, String> {
        let load = Load::pressure(pressure)?;
        self.recover(load, self.domain.load(load)?)
    }

    fn factor(domain: ValidatedModel<'mesh>) -> Result<Self, String> {
        let ValidatedModel {
            mesh,
            mask,
            tied,
            lambda,
            mu,
            ..
        } = &domain;
        let mut k = stiffness_blocks(mesh);
        let volume = assemble_stiffness(mesh, &mut k, *lambda, *mu, None)?;
        let xy = mesh.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
        let factor = if let Some(factor) = iterative(&k, mesh, mask, tied) {
            factor
        } else if mesh.cells.len() > 12_000 {
            // Large general meshes can have very different symbolic fill at the same cell count.
            let free = tied::effective_mask(mask, tied);
            let plan = structural_plan(&k, mesh, &free)?;
            MaterialModel::numeric_factor(&plan, &k, tied)?
        } else if tied.iter().any(|&on| on) {
            tied::TiedFactor::new(&k, &xy, mask, tied)
                .map(Factor::Tied)
                .ok_or(BAD_FACTOR)?
        } else {
            FixedFactor::new(&k, &xy, mask)
                .map(Factor::Fixed)
                .ok_or(BAD_FACTOR)?
        };
        Ok(Self {
            domain,
            k,
            factor,
            volume,
        })
    }

    fn recover(&self, load: Load, applied: AppliedLoad) -> Result<ResultField, String> {
        let Self {
            domain,
            k,
            factor,
            volume,
        } = self;
        let ValidatedModel {
            mesh,
            mask,
            tied,
            lambda,
            mu,
            ..
        } = domain;
        let AppliedLoad {
            weights,
            nodal,
            scale,
        } = applied;
        let area = weights.area;
        let n = mesh.points.len();
        let loads = nodal.iter().map(|v| [v.x, v.y, v.z]).collect::<Vec<_>>();
        let mut iterative = None;
        let disp = match factor {
            Factor::Fixed(factor) => factor.solve(&loads),
            Factor::Tied(factor) => factor.solve(&loads),
            Factor::Iterative(levels) => {
                let (x, stats) = levels.solve(k, &loads)?;
                iterative = Some(stats);
                Some(x)
            }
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
            let w = weights.nodal[a] / area;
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
        let mean_inward_mm = work / scale;
        if !mean_inward_mm.is_finite() || !mean.is_finite() {
            return Err("nonfinite displacement or load work".into());
        }
        let cell_fields = mesh
            .cells
            .iter()
            .map(|cell| (cell.map(|i| mesh.points[i]), cell.map(|i| u[i])));
        let l = [0.25; 4];
        let (axial_mpa, stress) = match load {
            Load::Force(f) => {
                let direction = f / scale;
                let axial_mpa = cell_fields
                    .map(|(x, u)| {
                        let value = axial(&x, &u, l, *lambda, *mu, direction);
                        value.is_finite().then_some(value).ok_or("nonfinite axial stress")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                (axial_mpa, Vec::new())
            }
            Load::Pressure(_) => {
                let stress = cell_fields
                    .map(|(x, u)| {
                        let value = tensor(&x, &u, l, *lambda, *mu);
                        value
                            .iter()
                            .all(|s| s.is_finite())
                            .then_some(value)
                            .ok_or("nonfinite stress tensor")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                (Vec::new(), stress)
            }
        };
        Ok(ResultField {
            u,
            reaction,
            moment_error,
            mean_loaded_u: mean,
            loaded_area: area,
            volume: *volume,
            mean_inward_mm,
            stress,
            axial_mpa,
            free_residual_n,
            iterative,
        })
    }
}

fn structural_plan(k: &Blocks, mesh: &Mesh, free: &[u8]) -> Result<FixedPlan, String> {
    let plan = if mesh.cells.len() > 12_000 {
        let xyz = mesh.points.iter().map(|p| [p.x, p.y, p.z]).collect::<Vec<_>>();
        FixedPlan::spatial(k, &xyz, free)
    } else {
        let xy = mesh.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>();
        FixedPlan::new(k, &xy, free)
    };
    plan.ok_or_else(|| BAD_FACTOR.into())
}

const BAD_FACTOR: &str = "stiffness is not positive definite; check restraints and mesh";

fn stiffness_blocks(mesh: &Mesh) -> Blocks {
    let groups: Vec<_> = mesh.cells.iter().map(|t| t.as_slice()).collect();
    Blocks::new(mesh.points.len(), &groups)
}

fn assemble_stiffness(
    mesh: &Mesh,
    k: &mut Blocks,
    lambda: f64,
    mu: f64,
    certified: Option<f64>,
) -> Result<f64, String> {
    let small = (5. - 5_f64.sqrt()) / 20.;
    let corners = certified.is_none().then(|| rules(0., 1.));
    let quadrature = rules(small, 1. - 3. * small);
    let mut volume = certified.unwrap_or(0.);
    for (id, cell) in mesh.cells.iter().enumerate() {
        let x = offsets(&cell.map(|a| mesh.points[a]));
        if let Some(corners) = &corners {
            volume += certified_volume(&x, corners).ok_or_else(|| {
                format!("cell {id}: curved Jacobian positivity check failed; refine the mesh")
            })?;
        }
        let slots = cell.map(|a| cell.map(|b| k.at(a, b)));
        // Keep element, quadrature and local pair updates in their original
        // order. This also preserves rounding when two pairs share a slot.
        for reference in &quadrature {
            let (g, j) = physical_gradients(&x, reference);
            let weight = j / 24.;
            let xyz = g.map(|v| [v.x, v.y, v.z]);
            for (a, slot_row) in slots.iter().enumerate() {
                let lambda_a = xyz[a].map(|v| lambda * v);
                let mu_a = xyz[a].map(|v| mu * v);
                for (b, &slot) in slot_row.iter().enumerate() {
                    let gb = xyz[b];
                    let block = &mut k.val[slot];
                    let diagonal = mu * g[a].dot(g[b]);
                    for (i, row) in block.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                        for (h, entry) in row.iter_mut().enumerate() {
                            let v =
                                lambda_a[i] * gb[h] + mu_a[h] * gb[i] + if i == h { diagonal } else { 0. };
                            *entry += v * weight;
                        }
                    }
                }
            }
        }
    }
    if !volume.is_finite() {
        return Err("mesh volume is out of range".into());
    }
    Ok(volume)
}

/// Opt-in retention of the symbolic factorization for isotropic material edits.
/// The mesh, load facets and restraints stay fixed. Each edit assembles and
/// factors fresh numeric values before replacing the current prepared operator.
pub struct MaterialModel<'mesh> {
    prepared: PreparedModel<'mesh>,
    /// The symbolic factor, kept for material edits; none when the problem solves iteratively.
    plan: Option<FixedPlan>,
}

impl<'mesh> MaterialModel<'mesh> {
    /// Restrain all three translations at the nodes in `mesh.fixed`.
    pub fn new(mesh: &'mesh Mesh, young: f64, nu: f64) -> Result<Self, String> {
        Self::prepare(ValidatedModel::new(mesh, young, nu, fixed_mask(mesh)?, &[])?)
    }

    /// Set free coordinate bits per node and optionally tie a group of free Z coordinates.
    pub fn with_restraints(
        mesh: &'mesh Mesh,
        young: f64,
        nu: f64,
        free: &[u8],
        tied_z: &[usize],
    ) -> Result<Self, String> {
        Self::prepare(ValidatedModel::new(mesh, young, nu, free.to_vec(), tied_z)?)
    }

    fn check_coefficients(lambda: f64, mu: f64) -> Result<(), String> {
        if !lambda.is_finite() || !mu.is_finite() || mu <= 0. {
            return Err("material coefficients are out of range".into());
        }
        Ok(())
    }

    fn prepare(domain: ValidatedModel<'mesh>) -> Result<Self, String> {
        Self::check_coefficients(domain.lambda, domain.mu)?;
        let mut k = stiffness_blocks(domain.mesh);
        let volume = assemble_stiffness(domain.mesh, &mut k, domain.lambda, domain.mu, None)?;
        let free = tied::effective_mask(&domain.mask, &domain.tied);
        let (plan, factor) = match iterative(&k, domain.mesh, &free, &domain.tied) {
            Some(factor) => (None, factor),
            None => {
                let plan = structural_plan(&k, domain.mesh, &free)?;
                let factor = Self::numeric_factor(&plan, &k, &domain.tied)?;
                (Some(plan), factor)
            }
        };
        Ok(Self {
            prepared: PreparedModel {
                domain,
                k,
                factor,
                volume,
            },
            plan,
        })
    }

    fn numeric_factor(plan: &FixedPlan, k: &Blocks, tied: &[bool]) -> Result<Factor, String> {
        // Constrained coefficients still contribute to recovered reactions.
        // The sparse factor may never visit them, including on a fully fixed mesh.
        if k.val.iter().flatten().any(|coefficient| !coefficient.is_finite()) {
            return Err("material stiffness is out of range".into());
        }
        // Limit the numeric panel itself. Symbolic storage and assembly have
        // separate lifetimes, and are not counted by this measurement.
        const PANEL_LIMIT: u64 = 1536 * 1024 * 1024;
        let bytes = plan.numeric_panel_bytes();
        if bytes > PANEL_LIMIT {
            return Err(format!(
                "sparse numeric factor requires {bytes} bytes, exceeding the {PANEL_LIMIT}-byte panel limit"
            ));
        }
        let fixed = plan
            .try_factor(k)
            .map_err(|err| format!("could not allocate sparse factor storage ({bytes}-byte panel): {err}"))?
            .ok_or(BAD_FACTOR)?;
        if tied.iter().any(|&on| on) {
            tied::TiedFactor::with_fixed(k, fixed, tied)
                .map(Factor::Tied)
                .ok_or_else(|| BAD_FACTOR.into())
        } else {
            Ok(Factor::Fixed(fixed))
        }
    }

    /// Apply an isotropic material edit. On failure, the previous model remains usable.
    pub fn set_material(&mut self, young: f64, nu: f64) -> Result<(), String> {
        let (lambda, mu) = lame(young, nu)?;
        Self::check_coefficients(lambda, mu)?;
        let domain = &self.prepared.domain;
        if (lambda.to_bits(), mu.to_bits()) == (domain.lambda.to_bits(), domain.mu.to_bits()) {
            return Ok(());
        }
        let mut k = self.prepared.k.zeroed_like();
        // The borrowed mesh cannot change, so the volume and positivity
        // certificate from preparation still apply to these coordinates.
        assemble_stiffness(domain.mesh, &mut k, lambda, mu, Some(self.prepared.volume))?;
        let factor = match self.plan.as_ref() {
            Some(plan) => Self::numeric_factor(plan, &k, &domain.tied)?,
            None => {
                let free = tied::effective_mask(&domain.mask, &domain.tied);
                iterative(&k, domain.mesh, &free, &domain.tied).ok_or(BAD_FACTOR)?
            }
        };
        self.prepared.domain.lambda = lambda;
        self.prepared.domain.mu = mu;
        self.prepared.k = k;
        self.prepared.factor = factor;
        Ok(())
    }

    /// Apply a total force distributed over the prepared boundary.
    pub fn solve_force(&self, force: Vec3) -> Result<ResultField, String> {
        self.prepared.solve_force(force)
    }

    /// Apply positive inward pressure over the prepared outward-wound boundary.
    pub fn solve_pressure(&self, pressure: f64) -> Result<ResultField, String> {
        self.prepared.solve_pressure(pressure)
    }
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
        let [a, b, c] = jacobian(&offsets(x), &derivatives(l));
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
    fn field_bits(field: ResultField) -> Vec<u64> {
        let xyz = |v: Vec3| [v.x, v.y, v.z];
        field
            .u
            .into_iter()
            .flat_map(xyz)
            .chain(xyz(field.reaction))
            .chain(xyz(field.moment_error))
            .chain(xyz(field.mean_loaded_u))
            .chain([
                field.loaded_area,
                field.volume,
                field.mean_inward_mm,
                field.free_residual_n,
            ])
            .chain(field.stress.into_iter().flatten())
            .chain(field.axial_mpa)
            .map(f64::to_bits)
            .collect()
    }

    #[test]
    fn curved_trim_uniform_traction_preserves_area_and_first_moment() {
        // x=s, y=t(1+s) on the reference triangle, with Jacobian 1+s.
        let x = [(0., 0.), (1., 0.), (0., 1.), (0.5, 0.), (0.5, 0.5), (0., 0.5)]
            .map(|(s, t)| Vec3::new(s, t * (1. + s), 0.));
        let (area, weights) = traction_weights(x);
        assert!((area - 2. / 3.).abs() < 1e-14);
        assert!((weights.iter().sum::<f64>() - area).abs() < 1e-14);
        assert!(weights[..3].iter().any(|w| w.abs() > 1e-3));
        let moment = x
            .into_iter()
            .zip(weights)
            .fold(Vec3::ZERO, |sum, (p, w)| sum + p * w);
        assert!((moment - Vec3::new(0.25, 4. / 15., 0.)).abs_max() < 1e-14);
    }

    #[test]
    fn a_small_edge_offset_changes_traction_on_an_arbitrarily_thin_face() {
        let h = f64::from_bits((1023 - 50) << 52);
        let delta = h / 16.;
        let p = Vec3::new;
        let x = [
            Vec3::ZERO,
            Vec3::X,
            p(0., h, 0.),
            p(0.5, delta, 0.),
            p(0.5, h / 2., 0.),
            p(0., h / 2., 0.),
        ];
        assert!(!affine_load_face(x));
        // In reference coordinates J=h-4*delta*r is positive everywhere.
        // The integrals of N0, N1, N2 against this linear Jacobian are
        // delta/30, -delta/15, delta/30 respectively.
        let (area, w) = traction_weights(x);
        assert!((area - (h / 2. - 2. * delta / 3.)).abs() < 1e-14 * h);
        for (got, exact) in w[..3].iter().zip([delta / 30., -delta / 15., delta / 30.]) {
            assert!((got - exact).abs() < 1e-14 * h);
        }
        let mut straight = x;
        straight[3].y = 0.;
        assert!(affine_load_face(straight));
        // These exact dyadic endpoints have an overflowing ordinary sum.
        let a = f64::MAX;
        let b = a.next_down().next_down();
        assert!(exact_midpoint(a, b, a.next_down()));
        assert!(!exact_midpoint(a, a.next_down(), a));
        assert!(!exact_midpoint(0., f64::from_bits(1), 0.));
    }

    #[test]
    fn prepared_replay_recomputes_force_and_tied_pressure_with_exact_recovery() {
        let mut points = unit_tet();
        points[9] += Vec3::Z * 0.03;
        let mesh = Mesh {
            points: points.to_vec(),
            cells: vec![std::array::from_fn(|i| i)],
            fixed: vec![0, 4, 6],
            loaded: vec![[1, 2, 3, 5, 9, 8]],
        };
        let force_model = PreparedModel::new(&mesh, 200_000., 0.29).unwrap();
        assert!(force_model.solve_force(Vec3::ZERO).is_err());
        for force in [Vec3::Z * 80., Vec3::new(-17., 12., 30.), Vec3::Z * 80.] {
            let field = force_model.solve_force(force).unwrap();
            assert!((field.reaction + force).length() < 1e-8);
            assert_eq!(field.axial_mpa.len(), 1);
            assert_eq!(
                field_bits(field),
                field_bits(solve(&mesh, 200_000., 0.29, force).unwrap())
            );
        }
        let mut free = [7; 10];
        for &id in &mesh.fixed {
            free[id] = 0;
        }
        let pressure_model = PreparedModel::with_restraints(&mesh, 200_000., 0.29, &free, &[1, 2]).unwrap();
        assert!(pressure_model.solve_pressure(f64::NAN).is_err());
        for pressure in [5., 1.7, 5.] {
            let field = pressure_model.solve_pressure(pressure).unwrap();
            assert_eq!(field.u[1].z.to_bits(), field.u[2].z.to_bits());
            assert!(field.mean_inward_mm > 0.);
            assert_eq!(field.stress.len(), 1);
            assert_eq!(
                field_bits(field),
                field_bits(solve_pressure(&mesh, 200_000., 0.29, &free, pressure, &[1, 2]).unwrap())
            );
        }
    }

    #[test]
    fn material_edits_match_fresh_fixed_and_tied_operators_and_are_atomic() {
        let mut points = unit_tet();
        points[9] += Vec3::Z * 0.03;
        let mesh = Mesh {
            points: points.to_vec(),
            cells: vec![std::array::from_fn(|i| i)],
            fixed: vec![0, 4, 6],
            loaded: vec![[1, 2, 3, 5, 9, 8]],
        };
        let mut free = [7; 10];
        for &id in &mesh.fixed {
            free[id] = 0;
        }
        let tied = [1, 2];
        let force = Vec3::new(-17., 12., 30.);
        let mut fixed = MaterialModel::new(&mesh, 200_000., 0.29).unwrap();
        let mut coupled = MaterialModel::with_restraints(&mesh, 200_000., 0.29, &free, &tied).unwrap();
        for (young, nu) in [
            (200_000., 0.29),
            (70_000., -0.15),
            (210_000., 0.4),
            (200_000., 0.29),
        ] {
            fixed.set_material(young, nu).unwrap();
            coupled.set_material(young, nu).unwrap();
            assert_eq!(
                field_bits(fixed.solve_force(force).unwrap()),
                field_bits(solve(&mesh, young, nu, force).unwrap())
            );
            for pressure in [5., 1.7] {
                let current = coupled.solve_pressure(pressure).unwrap();
                assert_eq!(current.u[1].z.to_bits(), current.u[2].z.to_bits());
                assert_eq!(
                    field_bits(current),
                    field_bits(solve_pressure(&mesh, young, nu, &free, pressure, &tied).unwrap())
                );
            }
        }
        let expected_force = field_bits(fixed.solve_force(force).unwrap());
        let expected_pressure = field_bits(coupled.solve_pressure(5.).unwrap());
        for (e, nu) in [(70_000., 0.5), (f64::MAX, 0.49)] {
            assert!(fixed.set_material(e, nu).is_err());
            assert!(coupled.set_material(e, nu).is_err());
            assert_eq!(field_bits(fixed.solve_force(force).unwrap()), expected_force);
            assert_eq!(field_bits(coupled.solve_pressure(5.).unwrap()), expected_pressure);
        }
        let mut fully_fixed = MaterialModel::with_restraints(&mesh, 200_000., 0.29, &[0; 10], &[]).unwrap();
        for (young, nu, diagnostic) in [
            (f64::MAX, 0.49, "material coefficients are out of range"),
            (f64::from_bits(1), 0.29, "material coefficients are out of range"),
            (1e308, 0., "material stiffness is out of range"),
        ] {
            assert_eq!(fully_fixed.set_material(young, nu).unwrap_err(), diagnostic);
            let field = fully_fixed.solve_force(force).unwrap();
            assert!(field.u.iter().all(|&u| u == Vec3::ZERO));
            assert!((field.reaction + force).length() < 1e-8);
        }
    }

    #[test]
    fn cold_load_rejects_invalid_area_before_building_stiffness() {
        let mut points = unit_tet();
        points[4] = Vec3::X * 0.23;
        let mesh = Mesh {
            points: points.to_vec(),
            cells: vec![std::array::from_fn(|i| i)],
            fixed: vec![0, 2, 3],
            loaded: vec![[0; 6]],
        };
        let err = solve(&mesh, 200_000., 0.29, Vec3::X).err().unwrap();
        assert_eq!(err, "invalid loaded area");
    }

    #[test]
    fn replay_refuses_nonfinite_recovered_work() {
        let mesh = Mesh {
            points: unit_tet().to_vec(),
            cells: vec![std::array::from_fn(|i| i)],
            fixed: vec![0, 4, 6],
            loaded: vec![[1, 2, 3, 5, 9, 8]],
        };
        let model = PreparedModel::new(&mesh, 1e-12, 0.29).unwrap();
        let err = model.solve_force(Vec3::Z * 1e154).err().unwrap();
        assert_eq!(err, "nonfinite displacement or load work");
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

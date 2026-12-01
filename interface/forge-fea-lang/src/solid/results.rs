//! A solid study solved for the editor: the displacement and nodal stress fields, and the
//! quantities a person reads from them, computed exactly as `forgecad fea STUDY --case NAME`.
use super::{Domain, Study};
pub use forge_fea::Mesh;
use forge_fea::{PreparedModel, ResultField};
use forge_math::Vec3;

/// The fields the editor draws and the numbers it reports.
#[derive(Clone, Debug)]
pub struct Results {
    /// Displacement at every node, mm.
    pub u: Vec<Vec3>,
    /// Nodal stress (the mean of the incident cells'): xx, yy, zz, xy, yz, zx, MPa.
    pub stress: Vec<[f64; 6]>,
    /// Von Mises stress at every node, MPa.
    pub von_mises: Vec<f64>,
    /// Reaction at the supports, N.
    pub reaction: Vec3,
    /// The applied load, N (a pressure's resultant on the loaded faces).
    pub applied: Vec3,
    pub free_residual_n: f64,
    /// Iterations and residual when the solve ran iteratively.
    pub iterative: Option<(usize, f64)>,
    pub unknowns: usize,
    /// Wall-clock of the solve, seconds; set by the caller that timed it.
    pub seconds: f64,
}

/// Von Mises stress of a stress tensor xx, yy, zz, xy, yz, zx.
pub fn von_mises(s: [f64; 6]) -> f64 {
    let [xx, yy, zz, xy, yz, zx] = s;
    let d = (xx - yy) * (xx - yy) + (yy - zz) * (yy - zz) + (zz - xx) * (zz - xx);
    (0.5 * d + 3. * (xy * xy + yz * yz + zx * zx)).sqrt()
}

/// Solve the study's active case on its mesh.
pub fn solve(study: &Study, domain: &Domain) -> Result<Results, String> {
    solve_mesh(study, &domain.mesh, domain.restraints.as_ref())
}

pub fn solve_mesh(
    study: &Study,
    mesh: &Mesh,
    restraints: Option<&(Vec<u8>, Vec<usize>)>,
) -> Result<Results, String> {
    let model = match restraints {
        Some((free, tied)) => PreparedModel::with_restraints(mesh, study.e, study.nu, free, tied)?,
        None => PreparedModel::new(mesh, study.e, study.nu)?,
    };
    let field: ResultField = match study.pressure {
        Some(p) => model.solve_pressure(p)?,
        None => model.solve_force(study.force)?,
    };
    let stress = forge_fea::recovered_stress(mesh, &field, study.e, study.nu);
    let unknowns = match restraints {
        Some((free, _)) => free.iter().map(|m| m.count_ones() as usize).sum(),
        None => 3 * (mesh.points.len() - mesh.fixed.len().min(mesh.points.len())),
    };
    Ok(Results {
        von_mises: stress.iter().map(|&s| von_mises(s)).collect(),
        applied: -field.reaction,
        reaction: field.reaction,
        free_residual_n: field.free_residual_n,
        iterative: field.iterative.map(|s| (s.iterations, s.relative_residual)),
        unknowns,
        seconds: 0.,
        u: field.u,
        stress,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn von_mises_of_simple_states() {
        assert_eq!(super::von_mises([100., 0., 0., 0., 0., 0.]), 100.);
        let shear = super::von_mises([0., 0., 0., 10., 0., 0.]);
        assert!((shear - 10. * 3_f64.sqrt()).abs() < 1e-12);
        assert_eq!(super::von_mises([50., 50., 50., 0., 0., 0.]), 0.);
    }
}

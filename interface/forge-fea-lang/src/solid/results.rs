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

/// A number for the sheet to 4 significant digits; very small or large ones as a power of ten.
pub fn sig(v: f64) -> String {
    sig_digits(v, 4)
}

/// A number to `digits` significant digits (at least 1): plainly between 0.001 and a million,
/// else as "5.02 × 10⁻¹⁰".
pub fn sig_digits(v: f64, digits: usize) -> String {
    let digits = digits.max(1);
    if v == 0. || !v.is_finite() {
        return if v == 0. { "0".into() } else { format!("{v}") };
    }
    let a = v.abs();
    if !(1e-3..1e6).contains(&a) {
        // the mantissa and exponent as Rust's exact decimal formatting gives them
        let text = format!("{v:.prec$e}", prec = digits - 1);
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        return format!("{mantissa} × 10{}", superscript(exponent));
    }
    let places = (digits as i32 - 1 - forge_lang::units::decimal_exponent(a)).max(0) as usize;
    format!("{v:.places$}")
}

fn superscript(exponent: &str) -> String {
    exponent
        .chars()
        .map(|c| match c {
            '-' => '⁻',
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            '9' => '⁹',
            c => c,
        })
        .collect()
}

/// A vector's components to 4 significant digits, those below 1e-9 of the largest as 0.
pub fn sig3(v: forge_math::Vec3) -> String {
    let big = v.x.abs().max(v.y.abs()).max(v.z.abs());
    let c = |x: f64| if x.abs() <= 1e-9 * big { "0".into() } else { sig(x) };
    format!("({}, {}, {})", c(v.x), c(v.y), c(v.z))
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

/// The results as a Markdown report: the study, its mesh and load, the extreme values and where
/// they are, the balance, and the CalculiX comparison when one ran. `title` names the study.
pub fn report(
    title: &str,
    study: &Study,
    mesh: &Mesh,
    r: &Results,
    calculix: Option<&super::calculix::Comparison>,
) -> String {
    use std::fmt::Write as _;
    let argmax = |v: &mut dyn Iterator<Item = f64>| {
        v.enumerate().fold(
            (0, f64::NEG_INFINITY),
            |(i, m), (j, x)| if x > m { (j, x) } else { (i, m) },
        )
    };
    let (n_vm, vm) = argmax(&mut r.von_mises.iter().copied());
    let (n_u, um) = argmax(&mut r.u.iter().map(|u| u.length()));
    let at = |n: usize| {
        let p = mesh.points[n];
        format!("node {} at {} mm", n + 1, sig3(Vec3::new(p.x, p.y, p.z)))
    };
    let mut out = format!("# {title}: linear static results\n\n");
    if let Some(case) = &study.active_case {
        writeln!(out, "Case **{case}**.").unwrap();
    }
    writeln!(
        out,
        "Isotropic elastic, E {} MPa, Poisson's ratio {}. {} nodes, {} quadratic tetrahedra (Tet10), \
         global size {} mm, {} unknowns.\n",
        sig(study.e),
        sig(study.nu),
        mesh.points.len(),
        mesh.cells.len(),
        sig(study.h),
        r.unknowns
    )
    .unwrap();
    match study.pressure {
        Some(p) => writeln!(out, "Load: pressure {} MPa on the loaded faces.\n", sig(p)).unwrap(),
        None => writeln!(out, "Load: force {} N on the loaded faces.\n", sig3(study.force)).unwrap(),
    }
    out.push_str("| Quantity | Value | Where |\n| --- | --- | --- |\n");
    writeln!(out, "| Max von Mises stress | {} MPa | {} |", sig(vm), at(n_vm)).unwrap();
    writeln!(out, "| Max displacement | {} mm | {} |", sig(um), at(n_u)).unwrap();
    writeln!(out, "| Applied load | {} N | |", sig3(r.applied)).unwrap();
    writeln!(out, "| Support reaction | {} N | |", sig3(r.reaction)).unwrap();
    writeln!(
        out,
        "| Free residual | {} N | |",
        sig_digits(r.free_residual_n, 2)
    )
    .unwrap();
    out.push('\n');
    match r.iterative {
        Some((it, res)) => writeln!(
            out,
            "Solved iteratively (p-multigrid CG): {it} iterations, relative residual {}.",
            sig_digits(res, 2)
        )
        .unwrap(),
        None => out.push_str("Solved directly (sparse Cholesky).\n"),
    }
    out.push_str("Stresses are nodal: the mean of the incident elements' values.\n");
    if let Some(c) = calculix {
        writeln!(
            out,
            "\n## CalculiX\n\nThe same input file (`forgecad fea --solid-deck`), run by CalculiX: the \
             largest nodal displacement difference is {} mm, {} of the peak; relative L2 {}. \
             CalculiX's support reaction is {} N.",
            sig_digits(c.max_difference_mm, 2),
            sig_digits(c.max_over_peak(), 2),
            sig_digits(c.relative_l2, 2),
            sig3(c.reaction_ccx)
        )
        .unwrap();
    }
    out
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

    #[test]
    fn numbers_read_at_four_significant_digits() {
        assert_eq!(super::sig(7.9804), "7.980");
        assert_eq!(super::sig(528.0000001), "528.0");
        assert_eq!(super::sig(0.00237), "0.002370");
        assert_eq!(super::sig(0.0000234), "2.340 × 10⁻⁵");
        assert_eq!(super::sig_digits(5.021e-10, 2), "5.0 × 10⁻¹⁰");
        assert_eq!(super::sig_digits(0.0010864, 3), "0.00109");
        assert_eq!(super::sig_digits(2.4e7, 2), "2.4 × 10⁷");
        assert_eq!(super::sig(0.), "0");
        assert_eq!(
            super::sig3(forge_math::Vec3::new(-2.3e-12, 1e-13, 528.)),
            "(0, 0, 528.0)"
        );
    }
}

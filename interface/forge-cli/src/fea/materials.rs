//! Recompute equilibrium on a fixed Tet10 mesh as its homogeneous elastic material changes.
use super::{Analysis, Domain, Metrics, Study};
use forge_fea::MaterialModel;
use std::{fmt::Write as _, path::Path, time::Instant};

pub(super) fn run(path: &Path, list: &str, timings: bool, case: Option<&str>) -> Result<String, String> {
    let values = list.split(',').map(parse_pair).collect::<Result<Vec<_>, _>>()?;
    super::run(path, Analysis::Materials { values, timings }, case)
}

fn parse_pair(item: &str) -> Result<(f64, f64), String> {
    let invalid =
        || format!("invalid material {item:?}: expected YOUNG_MPA:POISSON with E > 0 and -1 < nu < 0.5");
    let (young, poisson) = item.split_once(':').ok_or_else(invalid)?;
    let e = young.trim().parse::<f64>().map_err(|_| invalid())?;
    let nu = poisson.trim().parse::<f64>().map_err(|_| invalid())?;
    if !e.is_finite() || e <= 0. || !(nu > -1. && nu < 0.5) {
        return Err(invalid());
    }
    Ok((e, nu))
}

pub(super) fn evaluate(
    domain: &Domain,
    study: &Study,
    restraints: Option<(Vec<u8>, Vec<usize>)>,
    header: &str,
    values: &[(f64, f64)],
    timings: bool,
) -> Result<(String, Metrics), String> {
    let mut report = String::new();
    let mut metrics = Metrics::default();
    let mut model: Option<MaterialModel<'_>> = None;
    let mut revised = study.clone();
    for (index, &(e, nu)) in values.iter().enumerate() {
        let row = index + 1;
        let start = timings.then(Instant::now);
        let current = match model {
            Some(ref mut previous) => {
                previous.set_material(e, nu)?;
                previous
            }
            None => model.insert(match &restraints {
                Some((free, tied_z)) => MaterialModel::with_restraints(&domain.mesh, e, nu, free, tied_z)?,
                None => MaterialModel::new(&domain.mesh, e, nu)?,
            }),
        };
        elapsed(row, "stiffness preparation", start);
        let start = timings.then(Instant::now);
        let field = match study.pressure {
            Some(pressure) => current.solve_pressure(pressure)?,
            None => current.solve_force(study.force)?,
        };
        elapsed(row, "load solve and field recovery", start);
        let start = timings.then(Instant::now);
        revised.e = e;
        revised.nu = nu;
        writeln!(report, "material {e}:{nu}").unwrap();
        report.push_str(header);
        metrics = super::report_domain(domain, &revised, revised.force, &field, &mut report)?;
        elapsed(row, "CAD checks, probe sampling and report", start);
    }
    Ok((report, metrics))
}

fn elapsed(row: usize, phase: &str, start: Option<Instant>) {
    if let Some(start) = start {
        eprintln!(
            "FEA material {row} {phase} ms {:.6}",
            start.elapsed().as_secs_f64() * 1000.
        );
    }
}

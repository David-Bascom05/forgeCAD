//! Read-only CLI for a structural .fg companion study.
mod assembly;
mod assembly_deck;
mod assembly_mesh;
mod assembly_seam;
mod connections;
mod deck_readback;
mod materials;
mod prism;
mod revolved;
use forge_fea::{Mesh, PreparedModel, ResultField};
use forge_fea_lang::{Fields, ccx, fields, force_vector, scalar, shell, string};
use forge_lang::{Options, anchors::Asked, syntax};
use forge_math::Vec3;
use forge_topo::Name;
use std::{fmt::Write as _, fs, path::Path, process::ExitCode};

#[derive(Clone)]
struct BoreProbe {
    wall: String,
    offset: f64,
    width: f64,
}

#[derive(Clone)]
struct Study {
    part: String,
    domain: String,
    fixed: String,
    coupled_z: Option<String>,
    loaded: String,
    refine: Option<String>,
    h: f64,
    circumferential: Option<f64>,
    local_h: f64,
    e: f64,
    nu: f64,
    force: Vec3,
    pressure: Option<f64>,
    probe: Option<BoreProbe>,
}

fn read(mut fields: Fields<'_>) -> Result<Study, String> {
    let has_pressure = fields.contains_key("pressure_mpa");
    let mut take = |k: &str| fields.remove(k).ok_or_else(|| format!("missing study field {k}"));
    let part = string(take("part")?)?;
    let domain = string(take("domain")?)?;
    let quarter = domain == "revolved_quarter";
    let fixed = string(take(if quarter { "fixed_z" } else { "fixed" })?)?;
    let loaded = string(take("loaded")?)?;
    let e = scalar(take("young_mpa")?)?;
    let nu = scalar(take("poisson")?)?;
    let h = scalar(take("size_mm")?)?;
    let (force, pressure) = if quarter || has_pressure {
        let p = scalar(take("pressure_mpa")?)?;
        if p <= 0. {
            return Err("pressure_mpa must be positive".into());
        }
        (Vec3::ZERO, Some(p))
    } else {
        (force_vector(take("force_n")?, "force_n")?, None)
    };
    let circumferential = fields.remove("circumferential_mm").map(scalar).transpose()?;
    if circumferential.is_some_and(|h| !quarter || h <= 0.) {
        return Err("circumferential_mm requires a positive size in a quarter-revolution study".into());
    }
    let coupled_z = fields.remove("coupled_z").map(string).transpose()?;
    if coupled_z.is_some() && !quarter {
        return Err("coupled_z currently requires a revolved quarter".into());
    }
    let (refine, local_h) = match (fields.remove("refine"), fields.remove("local_mm")) {
        (Some(r), Some(s)) => (Some(string(r)?), scalar(s)?),
        (None, None) => (None, h),
        _ => return Err("refine and local_mm must appear together".into()),
    };
    let probe = match (
        fields.remove("probe_wall"),
        fields.remove("probe_offset_mm"),
        fields.remove("probe_width_mm"),
    ) {
        (None, None, None) => None,
        (Some(wall), Some(offset), Some(width)) => {
            let (offset, width) = (scalar(offset)?, scalar(width)?);
            if width <= 0. || offset <= width / 2. {
                return Err("probe cube must lie outside the bore".into());
            }
            Some(BoreProbe {
                wall: string(wall)?,
                offset,
                width,
            })
        }
        _ => return Err("probe_wall, probe_offset_mm and probe_width_mm must appear together".into()),
    };
    if let Some(k) = fields.keys().next() {
        return Err(format!("unknown study field {k}"));
    }
    if !(h > 0.
        && local_h > 0.
        && local_h <= h
        && e > 0.
        && nu > -1.
        && nu < 0.5
        && force.length().is_finite()
        && (force.length() > 0. || pressure.is_some()))
    {
        return Err("invalid material, force, or element sizes".into());
    }
    Ok(Study {
        part,
        domain,
        fixed,
        coupled_z,
        loaded,
        refine,
        h,
        circumferential,
        local_h,
        e,
        nu,
        force,
        pressure,
        probe,
    })
}

fn vtk(mesh: &Mesh, field: &ResultField, study: &Study) -> String {
    let mut s = format!(
        "# vtk DataFile Version 3.0\nForgeCAD structural study (mm, N, MPa)\nASCII\nDATASET UNSTRUCTURED_GRID\nPOINTS {} double\n",
        mesh.points.len()
    );
    for p in &mesh.points {
        writeln!(s, "{} {} {}", p.x, p.y, p.z).unwrap();
    }
    writeln!(s, "CELLS {} {}", mesh.cells.len(), 11 * mesh.cells.len()).unwrap();
    for cell in &mesh.cells {
        s.push_str("10");
        for i in cell {
            write!(s, " {i}").unwrap();
        }
        s.push('\n');
    }
    writeln!(s, "CELL_TYPES {}", mesh.cells.len()).unwrap();
    for _ in &mesh.cells {
        s.push_str("24\n");
    }
    writeln!(
        s,
        "POINT_DATA {}\nVECTORS displacement_mm double",
        mesh.points.len()
    )
    .unwrap();
    for v in &field.u {
        writeln!(s, "{} {} {}", v.x, v.y, v.z).unwrap();
    }
    if !field.stress.is_empty() {
        writeln!(s, "TENSORS recovered_stress_MPa double").unwrap();
        for [xx, yy, zz, xy, yz, zx] in forge_fea::recovered_stress(mesh, field, study.e, study.nu) {
            writeln!(s, "{xx} {xy} {zx}\n{xy} {yy} {yz}\n{zx} {yz} {zz}").unwrap();
        }
    }
    writeln!(s, "CELL_DATA {}", mesh.cells.len()).unwrap();
    if field.stress.is_empty() {
        writeln!(s, "SCALARS axial_stress_MPa double 1\nLOOKUP_TABLE default").unwrap();
        for v in &field.axial_mpa {
            writeln!(s, "{v}").unwrap();
        }
    } else {
        writeln!(s, "TENSORS stress_MPa double").unwrap();
        for &[xx, yy, zz, xy, yz, zx] in &field.stress {
            writeln!(s, "{xx} {xy} {zx}\n{xy} {yy} {yz}\n{zx} {yz} {zz}").unwrap();
        }
    }
    s
}

#[derive(Default)]
struct Metrics {
    cells: usize,
    displacement: f64,
    stress: Option<f64>,
}

enum Analysis<'a> {
    Solve,
    Inspect,
    Vtk(&'a Path),
    Refine(&'a str, usize),
    LoadScales { factors: Vec<f64>, timings: bool },
    Materials { values: Vec<(f64, f64)>, timings: bool },
}

fn load_scales(path: &Path, list: &str, timings: bool) -> Result<String, String> {
    let factors = list
        .split(',')
        .map(|item| {
            item.trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n != 0.)
                .ok_or_else(|| format!("invalid load scale {item:?}; expected a finite, nonzero number"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    run(path, Analysis::LoadScales { factors, timings })
}

fn run(path: &Path, analysis: Analysis<'_>) -> Result<String, String> {
    let inspect = matches!(analysis, Analysis::Inspect);
    let src = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let prog = syntax::parse(&src).map_err(|e| format!("study syntax: {e:?}"))?;
    let fields = fields(&prog)?;
    if shell::is_study(&fields) {
        if inspect {
            return shell::inspect_mesh(path, fields, None).map(|s| s.report);
        }
        return Err("shell preparation studies require --inspect or --shell-deck FILE.inp or --case-deck NAME FILE.inp".into());
    }
    if fields.contains_key("assembly") {
        if !inspect {
            return Err("assembly binding studies require --inspect".into());
        }
        return assembly::inspect(path, fields).map(|study| study.report());
    }
    let study = read(fields)?;
    let part = path.parent().unwrap_or(Path::new(".")).join(&study.part);
    let src = fs::read_to_string(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    if let Analysis::Refine(quantity, levels) = analysis {
        if !(2..=10).contains(&levels) {
            return Err("refinement requires 2 to 10 levels".into());
        }
        if quantity != "displacement" && (quantity != "stress" || study.probe.is_none()) {
            return Err("select displacement or stress (requires a probe)".into());
        }
        let measure = match (quantity, study.domain.as_str(), study.pressure) {
            ("stress", "revolved_quarter", _) => "mean probe hoop stress",
            ("stress", _, Some(_)) => "mean probe von Mises stress",
            ("stress", _, None) => "mean probe axial stress",
            (_, _, Some(_)) => "mean inward loaded displacement",
            _ => "mean displacement along force",
        };
        let mut study = study;
        let angular_label = if study.circumferential.is_some() {
            "  circumferential_mm"
        } else {
            ""
        };
        let mut report = format!(
            "observed mesh sensitivity: {measure} ({})\nlevel  global_mm  local_mm{angular_label}  Tet10  value  change_pct  elapsed_s\n",
            if quantity == "stress" { "MPa" } else { "mm" }
        );
        let mut prev: Option<f64> = None;
        let mut last_sign = 0.;
        let mut reversed = false;
        for level in 1..=levels {
            let start = std::time::Instant::now();
            let (_, m) = evaluate(&study, &src, part.parent(), &Analysis::Solve)
                .map_err(|e| format!("{report}stopped at level {level}: {e}"))?;
            let value = if quantity == "stress" {
                m.stress.ok_or("missing probe output")?
            } else {
                m.displacement
            };
            let change = prev.map(|p| value - p);
            if let Some(d) = change
                && d != 0.
            {
                reversed |= last_sign * d < 0.;
                last_sign = d.signum();
            }
            let pct = match (prev, change) {
                (Some(p), Some(d)) if p != 0. => format!("{:.5}", 100. * d / p.abs()),
                _ => "--".into(),
            };
            let angular = study
                .circumferential
                .map(|h| format!("  {h:.5}"))
                .unwrap_or_default();
            writeln!(
                report,
                "{level}  {:.5}  {:.5}{angular}  {}  {:.10e}  {pct}  {:.4}",
                study.h,
                study.local_h,
                m.cells,
                value,
                start.elapsed().as_secs_f64()
            )
            .unwrap();
            if reversed && !report.contains("change reversed") {
                report.push_str("change reversed direction across levels\n");
            }
            prev = Some(value);
            study.circumferential = study.circumferential.map(|h| h * 0.75);
            study.h *= 0.75;
            study.local_h *= 0.75;
        }
        Ok(report)
    } else {
        evaluate(&study, &src, part.parent(), &analysis).map(|(report, _)| report)
    }
}

fn evaluate(
    study: &Study,
    src: &str,
    dir: Option<&Path>,
    analysis: &Analysis<'_>,
) -> Result<(String, Metrics), String> {
    let (scales, timings) = if let Analysis::LoadScales { factors, timings } = analysis {
        for &scale in factors {
            if let Some(pressure) = study.pressure {
                let scaled = pressure * scale;
                if !scaled.is_finite() || scaled <= 0. {
                    return Err(format!(
                        "load scale {scale} requires a positive finite scaled pressure"
                    ));
                }
            } else {
                let norm = (study.force * scale).length();
                if !norm.is_finite() || norm == 0. {
                    return Err(format!(
                        "load scale {scale} requires a finite, nonzero scaled force"
                    ));
                }
            }
        }
        (Some(factors.as_slice()), *timings)
    } else if let Analysis::Materials { timings, .. } = analysis {
        (None, *timings)
    } else {
        (None, false)
    };
    let cad_start = timings.then(std::time::Instant::now);
    let mut asks = vec![study.fixed.clone(), study.loaded.clone()];
    asks.extend(study.refine.clone());
    asks.extend(study.probe.as_ref().map(|p| p.wall.clone()));
    asks.extend(study.coupled_z.clone());
    let opts = Options {
        asks,
        dir: dir.map(Path::to_owned),
        ..Default::default()
    };
    let (run, cache) = forge_lang::run(src, opts, Default::default());
    if !run.ok() {
        return Err(format!("part evaluation: {:?}", run.errors));
    }
    let quarter = study.domain == "revolved_quarter";
    let folded;
    let body = if study.domain == "solid" || quarter {
        if run.solids.len() != 1 || run.asm.is_some() || !run.sheets.is_empty() {
            return Err(
                "solid domain requires one authored solid; select a folded sheet by name for inspection"
                    .into(),
            );
        }
        run.body.as_ref()
    } else {
        // The selector saw the finished faces, including a bore made from two half-cylinders.
        folded = run
            .sheets
            .iter()
            .find(|s| s.id == study.domain)
            .and_then(|s| s.folded.clone())
            .map(forge_model::finish);
        folded.as_ref()
    }
    .ok_or_else(|| format!("unavailable physical domain {}", study.domain))?;
    let mass = forge_topo::mass::mass(body).map_err(|e| format!("domain mass properties: {e}"))?;
    let mut areas = Vec::new();
    let mut names = Vec::new();
    let mut report = format!("part {}\ndomain {}\n", study.part, study.domain);
    let labels = [if quarter { "fixed_z" } else { "fixed" }, "loaded"]
        .into_iter()
        .chain(study.refine.as_ref().map(|_| "refine"))
        .chain(study.probe.as_ref().map(|_| "probe"))
        .chain(study.coupled_z.as_ref().map(|_| "coupled_z"));
    for ((expr, value), label) in run.asked.iter().zip(labels) {
        let Asked::Faces(roles, _) = value else {
            return Err(format!("selection {expr} did not resolve to faces"));
        };
        let actual: std::collections::BTreeSet<Name> = roles
            .iter()
            .flat_map(|&n| forge_lang::build::role_faces(body, n))
            .map(|f| body.face(f).name)
            .collect();
        if actual.is_empty() {
            return Err(format!("selection {expr} is empty in domain {}", study.domain));
        }
        let area = mass
            .faces
            .iter()
            .filter(|(id, _)| actual.contains(&body.face(*id).name))
            .map(|(_, a)| a)
            .sum::<f64>();
        writeln!(report, "{label} {expr}: {} face(s), {area:.6} mm2", actual.len()).unwrap();
        areas.push(area);
        names.push(actual);
    }
    if !names[0].is_disjoint(&names[1]) {
        return Err("fixed and loaded faces overlap".into());
    }
    if matches!(analysis, Analysis::Inspect) {
        return Ok((report, Metrics::default()));
    }
    if study.domain != "solid" && !quarter {
        return Err("folded sheet inspection available; shell solve is unimplemented".into());
    }
    let (mesh, probe, restraints, fraction) = if quarter {
        let sector = revolved::mesh(study, &cache, body, &names)?;
        (
            sector.mesh,
            sector.probe,
            Some((sector.free, sector.tied_z)),
            0.25,
        )
    } else {
        let (mesh, probe) = prism::mesh(study, &cache, body, &names)?;
        (mesh, probe, None, 1.)
    };
    let domain = Domain {
        mesh,
        probe,
        fraction,
        cad_volume: mass.volume * fraction,
        loaded_area: areas[1] * fraction,
    };
    if let Some(start) = cad_start {
        eprintln!(
            "FEA CAD evaluation and meshing ms {:.6}",
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    if let Analysis::Materials { values, .. } = analysis {
        return materials::evaluate(&domain, study, restraints, &report, values, timings);
    }
    let prepare_start = timings.then(std::time::Instant::now);
    let model = match restraints {
        Some((free, tied_z)) => {
            PreparedModel::with_restraints(&domain.mesh, study.e, study.nu, &free, &tied_z)?
        }
        None => PreparedModel::new(&domain.mesh, study.e, study.nu)?,
    };
    if let Some(start) = prepare_start {
        eprintln!(
            "FEA operator assembly and factorization ms {:.6}",
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    let header = report;
    let mut report = String::new();
    let mut metrics = Metrics::default();
    for &scale in scales.unwrap_or(&[1.]) {
        if scales.is_some() {
            writeln!(report, "load scale {scale}").unwrap();
        }
        report.push_str(&header);
        let solve_start = timings.then(std::time::Instant::now);
        let force = study.force * scale;
        let field = if let Some(pressure) = study.pressure {
            model.solve_pressure(pressure * scale)?
        } else {
            model.solve_force(force)?
        };
        if let Some(start) = solve_start {
            eprintln!(
                "FEA scale {scale} load solve and field recovery ms {:.6}",
                start.elapsed().as_secs_f64() * 1000.
            );
        }
        let report_start = timings.then(std::time::Instant::now);
        metrics = domain.report(study, force, &field, &mut report)?;
        if let Analysis::Vtk(out) = analysis {
            if out.extension().is_none_or(|e| e != "vtk") {
                return Err("--vtk output requires .vtk extension".into());
            }
            fs::write(out, vtk(&domain.mesh, &field, study)).map_err(|e| e.to_string())?;
        }
        if let Some(start) = report_start {
            eprintln!(
                "FEA scale {scale} CAD checks, probe sampling and report ms {:.6}",
                start.elapsed().as_secs_f64() * 1000.
            );
        }
    }
    Ok((report, metrics))
}

struct Domain {
    mesh: Mesh,
    probe: Option<(Vec3, [Vec3; 8])>,
    fraction: f64,
    cad_volume: f64,
    loaded_area: f64,
}

impl Domain {
    fn report(
        &self,
        study: &Study,
        force: Vec3,
        field: &ResultField,
        report: &mut String,
    ) -> Result<Metrics, String> {
        let mesh = &self.mesh;
        let fraction = self.fraction;
        let area_tol = if study.pressure.is_some() { 1e-3 } else { 1e-8 };
        if !self.loaded_area.is_finite()
            || !field.loaded_area.is_finite()
            || (self.loaded_area - field.loaded_area).abs() > area_tol * self.loaded_area
        {
            return Err("loaded mesh area disagrees with the selected CAD faces".into());
        }
        if !self.cad_volume.is_finite()
            || !field.volume.is_finite()
            || (field.volume - self.cad_volume).abs() > 1e-3 * self.cad_volume
        {
            return Err(
                "mesh volume differs from the evaluated CAD domain by more than 0.1%; refine the mesh".into(),
            );
        }
        let mut metrics = Metrics {
            cells: mesh.cells.len(),
            displacement: field.mean_inward_mm,
            stress: None,
        };
        if study.pressure.is_some() {
            writeln!(
                report,
                "model fraction {fraction}\nmean inward displacement mm {:.12}",
                field.mean_inward_mm
            )
            .unwrap();
        }
        writeln!(report, "Tet10 elements {}", mesh.cells.len()).unwrap();
        writeln!(report, "nodes {}", mesh.points.len()).unwrap();
        writeln!(report, "CAD volume mm3 {:.9}", self.cad_volume).unwrap();
        writeln!(report, "mesh volume mm3 {:.9}", field.volume).unwrap();
        writeln!(report, "loaded area mm2 {:.9}", field.loaded_area).unwrap();
        writeln!(report, "mean loaded displacement mm {:?}", field.mean_loaded_u).unwrap();
        writeln!(report, "reaction N {:?}", field.reaction).unwrap();
        writeln!(report, "moment imbalance N mm {:?}", field.moment_error).unwrap();
        writeln!(report, "free residual N {:.6e}", field.free_residual_n).unwrap();
        if let Some((centre, samples)) = self.probe {
            if study.domain == "revolved_quarter" {
                let mut radial = 0.;
                let mut hoop = 0.;
                for p in samples {
                    let [xx, yy, _, xy, _, _] = forge_fea::sample_stress(mesh, field, study.e, study.nu, p)?;
                    let r = (p.x * p.x + p.y * p.y).sqrt();
                    let (c, s) = (p.x / r, p.y / r);
                    radial += (c * c * xx + s * s * yy + 2. * c * s * xy) / 8.;
                    hoop += (s * s * xx + c * c * yy - 2. * c * s * xy) / 8.;
                }
                if !radial.is_finite() {
                    return Err("nonfinite probe radial stress".into());
                }
                metrics.stress = Some(hoop);
                writeln!(report,"probe centre mm {centre:?}\nprobe radial stress MPa {radial:.9}\nprobe hoop stress MPa {hoop:.9}").unwrap();
            } else if study.pressure.is_some() {
                let mut mises = 0.;
                for point in samples {
                    let [x, y, z, xy, yz, zx] =
                        forge_fea::sample_stress(mesh, field, study.e, study.nu, point)?;
                    mises += (((x - y) * (x - y) + (y - z) * (y - z) + (z - x) * (z - x)) / 2.
                        + 3. * (xy * xy + yz * yz + zx * zx))
                        .sqrt()
                        / 8.;
                }
                metrics.stress = Some(mises);
                writeln!(
                    report,
                    "probe centre mm {centre:?}\nprobe mean von Mises stress MPa {mises:.9}"
                )
                .unwrap();
            } else {
                let stress = forge_fea::sample_axial(mesh, field, study.e, study.nu, force, &samples)?;
                let mean = stress.iter().sum::<f64>() / stress.len() as f64;
                writeln!(
                    report,
                    "probe centre mm {centre:?}\nprobe mean axial stress MPa {mean:.9}"
                )
                .unwrap();
                metrics.stress = Some(mean);
            }
        }
        if metrics.stress.is_some_and(|s| !s.is_finite()) {
            return Err("nonfinite probe stress".into());
        }
        Ok(metrics)
    }
}

fn inspect_assembly(p: &Path) -> Result<assembly::Inspection, String> {
    let src = fs::read_to_string(p).map_err(|e| e.to_string())?;
    let prog = syntax::parse(&src).map_err(|e| format!("study syntax: {e:?}"))?;
    assembly::inspect(p, fields(&prog)?)
}

fn compare(path: &Path, baseline: &Path) -> Result<String, String> {
    let old = inspect_assembly(baseline).map_err(|e| format!("baseline {}: {e}", baseline.display()))?;
    let new = inspect_assembly(path).map_err(|e| format!("current {}: {e}", path.display()))?;
    new.compare(&old)
}

fn mesh_signature(path: &Path) -> Result<String, String> {
    let source = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let program = forge_lang::syntax::parse(&source).map_err(|e| format!("study syntax: {e:?}"))?;
    let fields = fields(&program)?;
    let signature = if fields.contains_key("assembly") {
        forge_fea_lang::AssemblyCache::default()
            .update(path, &source)?
            .signature()
    } else {
        forge_fea_lang::preview(path, &source)?.signature()
    };
    Ok(format!("{signature}\n"))
}

fn edit_edge(
    path: &Path,
    element: &str,
    edge: &str,
    append: fn(&str, &forge_fea_lang::Preview, usize, usize) -> Result<String, String>,
) -> Result<String, String> {
    let element = element.parse().map_err(|_| "expected a one-based S3 element number")?;
    let edge = edge.parse().map_err(|_| "expected local edge 1, 2 or 3")?;
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let original = forge_fea_lang::preview(path, &source)?;
    let edited = append(&source, &original, element, edge)?;
    let revised = forge_fea_lang::preview(path, &edited)?;
    if let Some(issue) = revised.quality_issue {
        eprintln!("FEA draft: {issue}. The solver deck requires all elements to pass.");
    }
    let head = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if head != source || !forge_lang::deps::Deps::current_many([&original.dependencies, &revised.dependencies]) {
        return Err("shell inputs changed while validating the edge edit; retry on the revised model".into());
    }
    Ok(edited)
}

pub fn command(args: &[String]) -> ExitCode {
    let result = match args {
        [p, flag, element, edge] if flag == "--swap-edge" => edit_edge(Path::new(p), element, edge, forge_fea_lang::append_edge_swap),
        [p, flag, element, edge] if flag == "--split-edge" => edit_edge(Path::new(p), element, edge, forge_fea_lang::append_edge_split),
        [p, flag, list] if flag == "--materials" => materials::run(Path::new(p), list, false),
        [p, flag, list, timing] if flag == "--materials" && timing == "--timings" => materials::run(Path::new(p), list, true),
        [p, flag, list] if flag == "--load-scales" => load_scales(Path::new(p), list, false),
        [p, flag, list, timing] if flag == "--load-scales" && timing == "--timings" => load_scales(Path::new(p), list, true),
        [p, flag] if flag == "--mesh-signature" => mesh_signature(Path::new(p)),
        [p,flag,case,out] if flag == "--assembly-case-deck" => assembly_deck::export(Path::new(p),case,Path::new(out)),
        [p, flag] if flag == "--assembly-mesh" => assembly_mesh::run(Path::new(p), false),
        [p, flag, list] if flag == "--assembly-mesh" && list == "--list" => assembly_mesh::run(Path::new(p), true),
        [p, flag] if flag == "--check-deck" => deck_readback::check(Path::new(p)),
        [p, flag] if flag == "--connections" => connections::run(Path::new(p),false,None),
        [p, flag, list] if flag == "--connections" && list == "--list" => connections::run(Path::new(p),true,None),
        [p, flag, cmp, old] if flag == "--connections" && cmp == "--compare" => connections::run(Path::new(p),false,Some(Path::new(old))),
        [p, flag, out] if flag == "--shell-deck" => shell::export(Path::new(p), Path::new(out), None),
        [p,flag,case,out] if flag == "--case-deck" => shell::export(Path::new(p), Path::new(out), Some(case)),
        [p] => run(Path::new(p), Analysis::Solve),
        [p, flag] if flag == "--inspect" => run(Path::new(p), Analysis::Inspect),
        [p, flag, output] if flag == "--preview" => inspect_assembly(Path::new(p)).and_then(|s| s.preview(Path::new(output))),
        [p, flag, baseline] if flag == "--compare" => compare(Path::new(p), Path::new(baseline)),
        [p, flag, out] if flag == "--vtk" => run(Path::new(p), Analysis::Vtk(Path::new(out))),
        [p,flag,q,levels] if flag=="--refine"=>levels.parse().map_err(|_|"invalid level count".to_string()).and_then(|n|run(Path::new(p), Analysis::Refine(q,n))),
        _ => Err("usage: forgecad fea CASE.inp --check-deck\n       forgecad fea MANIFEST.fg --assembly-mesh [--list] | --mesh-signature | --assembly-case-deck NAME CASE.inp\n       forgecad fea ASSEMBLY_OR_MANIFEST.fg --connections [--list | --compare BASELINE.fg]\n       forgecad fea STUDY.fg [--inspect | --mesh-signature | --compare BASELINE.fg | --preview VIEW.png | --vtk RESULT.vtk | --shell-deck MODEL.inp | --case-deck NAME CASE.inp | --refine displacement|stress LEVELS]\n       forgecad fea SHELL_STUDY.fg --swap-edge|--split-edge ELEMENT EDGE (print updated recipe, local edges 1=AB, 2=BC, 3=CA)\n       forgecad fea SOLID_STUDY.fg --load-scales FACTOR[,FACTOR...] [--timings]\n       Reuse one mesh and factorization. Each nonzero factor multiplies the original force or pressure. Pressure scales must be positive. Timings are in milliseconds on stderr.\n       forgecad fea SOLID_STUDY.fg --materials YOUNG_MPA:POISSON[,YOUNG_MPA:POISSON...] [--timings]\n       Compute fields for each material on the same mesh and restraints.".into()),
    };
    match result {
        Ok(s) => {
            print!("{s}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("FEA: {e}");
            ExitCode::FAILURE
        }
    }
}

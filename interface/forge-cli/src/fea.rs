//! Read-only CLI for a structural .fg companion study.
mod assembly;
mod assembly_deck;
mod assembly_mesh;
mod assembly_seam;
mod connections;
mod deck_readback;
mod linear_volume;
mod materials;
mod solid_deck;
use forge_fea::{Mesh, PreparedModel, ResultField};
use forge_fea_lang::solid::{self, Domain, Study};
use forge_fea_lang::{Fields, ccx, fields, scalar, shell, string};
use forge_lang::syntax;
use forge_math::Vec3;
use std::{fmt::Write as _, fs, path::Path, process::ExitCode};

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
    InspectFaces,
    Vtk(&'a Path),
    SolidDeck(&'a Path),
    Refine(&'a str, usize),
    LoadScales { factors: Vec<f64>, timings: bool },
    Materials { values: Vec<(f64, f64)>, timings: bool },
}

fn load_scales(path: &Path, list: &str, timings: bool, case: Option<&str>) -> Result<String, String> {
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
    run(path, Analysis::LoadScales { factors, timings }, case)
}

fn run(path: &Path, analysis: Analysis<'_>, case: Option<&str>) -> Result<String, String> {
    let inspect = matches!(analysis, Analysis::Inspect);
    let src = selected_source(path, case)?;
    let prog = syntax::parse(&src).map_err(|e| format!("study syntax: {e:?}"))?;
    let fields = fields(&prog)?;
    if shell::is_study(&fields) {
        if inspect {
            return shell::inspect_mesh(path, fields, None).map(|s| s.report);
        }
        return Err("shell preparation studies require --inspect or --shell-deck FILE.inp or --case-deck NAME FILE.inp".into());
    }
    if fields.contains_key("assembly") {
        if inspect && fields.contains_key("solid_studies") {
            return assembly_mesh::run(path, false);
        }
        if !inspect {
            return Err("assembly binding studies require --inspect".into());
        }
        return assembly::inspect(path, fields).map(|study| study.report());
    }
    let study = solid::read(fields)?;
    if inspect
        && matches!(
            study.domain.as_str(),
            "solid" | "revolved_quarter" | "imported_solid"
        )
    {
        return solid::prepare(path, &src).map(|view| view.report);
    }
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
                .map_err(|e| format!("{report}stopped at level {level}: {}", study.case_error(e)))?;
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
        evaluate(&study, &src, part.parent(), &analysis)
            .map(|(report, _)| report)
            .map_err(|e| study.case_error(e))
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
    let solid::Binding {
        domain,
        report,
        inspection,
    } = solid::bind(
        study,
        src,
        dir,
        None,
        matches!(analysis, Analysis::Inspect | Analysis::InspectFaces),
    )?;
    let Some(mut domain) = domain else {
        return Ok((report, Metrics::default()));
    };
    let restraints = domain.restraints.take();
    if inspection.is_some()
        || study.min_quality > 0.
        || study.pressure.is_some()
        || !study.tet_splits.is_empty()
        || !study.mesh_controls.is_empty()
        || matches!(analysis, Analysis::SolidDeck(_))
    {
        let inspection = inspection.map_or_else(|| forge_fea::inspect_tets(&domain.mesh), Ok)?;
        if let Some(issue) = solid::quality_issue(study, &domain, &inspection) {
            return Err(issue);
        }
    }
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
    let model = match &restraints {
        Some((free, tied_z)) => {
            PreparedModel::with_restraints(&domain.mesh, study.e, study.nu, free, tied_z)?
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
        metrics = report_domain(&domain, study, force, &field, &mut report)?;
        if let Analysis::SolidDeck(out) = analysis {
            solid_deck::export(
                out,
                &domain.mesh,
                study,
                restraints.as_ref().map(|(f, t)| (f.as_slice(), t.as_slice())),
            )?;
        }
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

fn report_domain(
    domain: &Domain,
    study: &Study,
    force: Vec3,
    field: &ResultField,
    report: &mut String,
) -> Result<Metrics, String> {
    let mesh = &domain.mesh;
    let fraction = domain.fraction;
    let area_tol = domain.loaded_area_tolerance;
    if !domain.loaded_area.is_finite()
        || !field.loaded_area.is_finite()
        || (domain.loaded_area - field.loaded_area).abs() > area_tol * domain.loaded_area
    {
        return Err("loaded mesh area disagrees with the selected CAD faces".into());
    }
    if !domain.cad_volume.is_finite()
        || !field.volume.is_finite()
        || (field.volume - domain.cad_volume).abs() > study.max_relative_volume_error * domain.cad_volume
    {
        return Err(format!(
            "mesh volume differs from the evaluated CAD domain by more than {}%; refine the mesh",
            100. * study.max_relative_volume_error
        ));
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
    writeln!(report, "CAD volume mm3 {:.9}", domain.cad_volume).unwrap();
    writeln!(report, "mesh volume mm3 {:.9}", field.volume).unwrap();
    writeln!(report, "loaded area mm2 {:.9}", field.loaded_area).unwrap();
    writeln!(report, "mean loaded displacement mm {:?}", field.mean_loaded_u).unwrap();
    writeln!(report, "reaction N {:?}", field.reaction).unwrap();
    writeln!(report, "moment imbalance N mm {:?}", field.moment_error).unwrap();
    writeln!(report, "free residual N {:.6e}", field.free_residual_n).unwrap();
    if let Some(s) = field.iterative {
        writeln!(
            report,
            "solver p-multigrid CG: {} iterations, relative residual {:.1e}, linear level {} nodes",
            s.iterations, s.relative_residual, s.coarse_nodes
        )
        .unwrap();
    }
    if let Some((centre, samples)) = domain.probe {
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
                let [x, y, z, xy, yz, zx] = forge_fea::sample_stress(mesh, field, study.e, study.nu, point)?;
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

fn selected_source(path: &Path, case: Option<&str>) -> Result<String, String> {
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    match case {
        Some(name) => solid::set_active_case(&source, name),
        None => Ok(source),
    }
}

fn inspect_boundary(path: &Path, chord: &str) -> Result<solid::boundary::Boundary, String> {
    let chord = chord
        .parse::<f64>()
        .map_err(|_| "expected chord tolerance in mm")?;
    if !chord.is_finite() || chord <= 0. {
        return Err("expected positive finite chord tolerance in mm".into());
    }
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (run, _) = forge_lang::run(
        &source,
        forge_lang::Options {
            dir: path.parent().map(Path::to_owned),
            ..Default::default()
        },
        Default::default(),
    );
    if !run.ok() {
        return Err(format!("part evaluation: {:?}", run.errors));
    }
    if run.asm.is_some() || run.solids.len() != 1 || !run.sheets.is_empty() {
        return Err("boundary inspection requires exactly one solid".into());
    }
    let body = run.body.as_ref().ok_or("missing evaluated solid")?;
    solid::boundary::prepare(body, chord)
}

fn split_tet(path: &Path, element: &str, case: Option<&str>) -> Result<String, String> {
    let cell = element
        .parse::<usize>()
        .ok()
        .and_then(|id| id.checked_sub(1))
        .ok_or("expected a one-based Tet10 element number")?;
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let selected = match case {
        Some(name) => solid::set_active_case(&source, name)?,
        None => source.clone(),
    };
    let before = solid::prepare(path, &selected)?;
    let edited = forge_fea_lang::solid_edit::append_split(&selected, &before.domain.mesh, cell)?;
    let after = solid::prepare(path, &edited)?;
    if fs::read_to_string(path).map_err(|e| e.to_string())? != source
        || !forge_lang::deps::Deps::current_many([&before.dependencies, &after.dependencies])
    {
        return Err("solid inputs changed while validating the split; retry on the revised model".into());
    }
    Ok(edited)
}

fn mesh_signature(path: &Path, case: Option<&str>) -> Result<String, String> {
    let source = selected_source(path, case)?;
    let program = forge_lang::syntax::parse(&source).map_err(|e| format!("study syntax: {e:?}"))?;
    let fields = fields(&program)?;
    let signature = if fields.contains_key("assembly") && fields.contains_key("solid_studies") {
        forge_fea_lang::assembly::solid_signature(path)?
    } else if fields.contains_key("assembly") {
        forge_fea_lang::AssemblyCache::default()
            .update(path, &source)?
            .signature()
    } else {
        if shell::is_study(&fields) {
            forge_fea_lang::preview(path, &source)?.signature()
        } else {
            solid::prepare(path, &source)?.signature()
        }
    };
    Ok(format!("{signature}\n"))
}

fn edit_edge(
    path: &Path,
    element: &str,
    edge: &str,
    operation: forge_fea_lang::ShellEdgeEdit,
) -> Result<String, String> {
    let element = element
        .parse()
        .map_err(|_| "expected a one-based S3 element number")?;
    let edge = edge.parse().map_err(|_| "expected local edge 1, 2 or 3")?;
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut preview = forge_fea_lang::preview(path, &source)?;
    let edited = forge_fea_lang::apply_edge_edit(&mut preview, &source, operation, element, edge)?;
    let head = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if head != source || !preview.dependencies.current() {
        return Err("shell inputs changed while validating the edge edit; retry on the revised model".into());
    }
    if let Some(issue) = preview.quality_issue {
        eprintln!("FEA draft: {issue}. The solver deck requires all elements to pass.");
    }
    Ok(edited)
}

fn solid_case(path: &Path, name: &str, output: Option<(&str, &Path)>) -> Result<String, String> {
    let solution = forge_fea_lang::assembly::solid_case(path, name)?;
    if let Some((format, out)) = output {
        if format == "--solid-deck" {
            solid_deck::export(out, &solution.mesh, &solution.material, None)?;
        } else {
            if out.extension().and_then(|v| v.to_str()) != Some("vtk") {
                return Err("bonded result output must end in .vtk".into());
            }
            let text = vtk(&solution.mesh, &solution.field, &solution.material);
            assembly_deck::publish(out, |file| {
                std::io::Write::write_all(file, text.as_bytes()).map_err(|e| e.to_string())
            })?;
        }
    }
    Ok(solution.report)
}

fn study_operation(path: &Path, flags: &[String], case: Option<&str>) -> Option<Result<String, String>> {
    Some(match flags {
        [flag, element] if flag == "--split-tet" => split_tet(path, element, case),
        [flag, list] if flag == "--materials" => materials::run(path, list, false, case),
        [flag, list, timing] if flag == "--materials" && timing == "--timings" => {
            materials::run(path, list, true, case)
        }
        [flag, list] if flag == "--load-scales" => load_scales(path, list, false, case),
        [flag, list, timing] if flag == "--load-scales" && timing == "--timings" => {
            load_scales(path, list, true, case)
        }
        [flag] if flag == "--mesh-signature" => mesh_signature(path, case),
        [flag, out] if flag == "--solid-deck" => run(path, Analysis::SolidDeck(Path::new(out)), case),
        [] => run(path, Analysis::Solve, case),
        [flag] if flag == "--inspect-faces" => run(path, Analysis::InspectFaces, case),
        [flag] if flag == "--inspect" => run(path, Analysis::Inspect, case),
        [flag, out] if flag == "--vtk" => run(path, Analysis::Vtk(Path::new(out)), case),
        [flag, q, levels] if flag == "--refine" => levels
            .parse()
            .map_err(|_| "invalid level count".to_string())
            .and_then(|n| run(path, Analysis::Refine(q, n), case)),
        _ => return None,
    })
}

pub fn command(args: &[String]) -> ExitCode {
    let standalone = match args {
        [path, flag, name, rest @ ..] if flag == "--case" => Some(
            study_operation(Path::new(path), rest, Some(name))
                .unwrap_or_else(|| Err("unsupported named solid case operation".into())),
        ),
        [path, rest @ ..] => study_operation(Path::new(path), rest, None),
        _ => None,
    };
    let result = standalone.unwrap_or_else(||match args {
        [p,flag,chord] if flag=="--inspect-boundary" => inspect_boundary(Path::new(p),chord).map(|b| b.report()),
        [p,flag,chord] if flag=="--inspect-volume" => linear_volume::inspect(&inspect_boundary(Path::new(p), chord)?, None),
        [p,flag,chord,vtk,out] if flag=="--inspect-volume" && vtk=="--vtk" => linear_volume::inspect(&inspect_boundary(Path::new(p), chord)?, Some(Path::new(out))),
        [p,flag,name] if flag=="--solid-assembly-case" => solid_case(Path::new(p),name,None),
        [p,flag,name,format,out] if flag=="--solid-assembly-case" && matches!(format.as_str(),"--vtk"|"--solid-deck") => solid_case(Path::new(p),name,Some((format,Path::new(out)))),
        [p, flag, element, edge] if flag == "--swap-edge" => edit_edge(Path::new(p), element, edge, forge_fea_lang::ShellEdgeEdit::Swap),
        [p, flag, element, edge] if flag == "--split-edge" => edit_edge(Path::new(p), element, edge, forge_fea_lang::ShellEdgeEdit::Split),
        [p,flag,case,out] if flag == "--assembly-case-deck" => assembly_deck::export(Path::new(p),case,Path::new(out)),
        [p, flag] if flag == "--assembly-mesh" => assembly_mesh::run(Path::new(p), false),
        [p, flag, list] if flag == "--assembly-mesh" && list == "--list" => assembly_mesh::run(Path::new(p), true),
        [p, flag] if flag == "--check-deck" => deck_readback::check(Path::new(p)),
        [p, flag] if flag == "--connections" => connections::run(Path::new(p),false,None),
        [p, flag, list] if flag == "--connections" && list == "--list" => connections::run(Path::new(p),true,None),
        [p, flag, cmp, old] if flag == "--connections" && cmp == "--compare" => connections::run(Path::new(p),false,Some(Path::new(old))),
        [p, flag, out] if flag == "--shell-deck" => shell::export(Path::new(p), Path::new(out), None),
        [p,flag,case,out] if flag == "--case-deck" => shell::export(Path::new(p), Path::new(out), Some(case)),
        [p, flag, output] if flag == "--preview" => inspect_assembly(Path::new(p)).and_then(|s| s.preview(Path::new(output))),
        [p, flag, baseline] if flag == "--compare" => compare(Path::new(p), Path::new(baseline)),
        _ => Err("usage: forgecad fea PART.fg --inspect-boundary CHORD_MM\n       forgecad fea PART.fg --inspect-volume CHORD_MM [--vtk MESH.vtk]\n       forgecad fea CASE.inp --check-deck\n       forgecad fea MANIFEST.fg --assembly-mesh [--list] | --mesh-signature | --assembly-case-deck NAME CASE.inp | --solid-assembly-case NAME [--vtk RESULT.vtk | --solid-deck MODEL.inp]\n       forgecad fea ASSEMBLY_OR_MANIFEST.fg --connections [--list | --compare BASELINE.fg]\n       forgecad fea STUDY.fg [--inspect | --mesh-signature | --compare BASELINE.fg | --preview VIEW.png | --vtk RESULT.vtk | --shell-deck MODEL.inp | --case-deck NAME CASE.inp | --refine displacement|stress LEVELS]\n       forgecad fea SHELL_STUDY.fg --swap-edge|--split-edge ELEMENT EDGE (print updated recipe, local edges 1=AB, 2=BC, 3=CA)\n       forgecad fea SOLID_STUDY.fg --case NAME [--inspect | --solid-deck MODEL.inp | --vtk RESULT.vtk | other solid operation]\n       forgecad fea SOLID_STUDY.fg --inspect-faces (CAD selectors only)\n       forgecad fea SOLID_STUDY.fg --split-tet ELEMENT (print updated recipe)\n       forgecad fea SOLID_STUDY.fg --solid-deck MODEL.inp\n       forgecad fea SOLID_STUDY.fg --load-scales FACTOR[,FACTOR...] [--timings]\n       Reuse one mesh and factorization. Each nonzero factor multiplies the original force or pressure. Pressure scales must be positive. Timings are in milliseconds on stderr.\n       forgecad fea SOLID_STUDY.fg --materials YOUNG_MPA:POISSON[,YOUNG_MPA:POISSON...] [--timings]\n       Compute fields for each material on the same mesh and restraints.".into()),
    });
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

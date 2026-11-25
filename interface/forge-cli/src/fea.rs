//! Read-only CLI for a structural .fg companion study.
mod prism;
use forge_fea::{Mesh, ResultField};
use forge_lang::{
    Options,
    anchors::Asked,
    syntax::{self, ExprKind, StmtKind, Unit},
};
use forge_math::Vec3;
use forge_topo::Name;
use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path, process::ExitCode};

struct BoreProbe {
    wall: String,
    offset: f64,
    width: f64,
}

struct Study {
    part: String,
    domain: String,
    fixed: String,
    loaded: String,
    refine: Option<String>,
    h: f64,
    local_h: f64,
    e: f64,
    nu: f64,
    force: Vec3,
    probe: Option<BoreProbe>,
}

fn read(src: &str) -> Result<Study, String> {
    let prog = syntax::parse(src).map_err(|e| format!("study syntax: {e:?}"))?;
    if !matches!(prog.first().map(|s|&s.kind),Some(StmtKind::Expr(e)) if matches!(&e.kind,ExprKind::Name(s) if s=="structural"))
    {
        return Err("study must start with structural".into());
    }
    let mut fields = BTreeMap::new();
    for st in prog.iter().skip(1) {
        let StmtKind::Assign { name, value } = &st.kind else {
            return Err("expected a study field assignment".into());
        };
        if fields.insert(name.as_str(), &value.kind).is_some() {
            return Err(format!("duplicate field {name}"));
        }
    }
    let mut take = |k: &str| fields.remove(k).ok_or_else(|| format!("missing study field {k}"));
    fn scalar(v: &ExprKind) -> Result<f64, String> {
        match v {
            ExprKind::Num(x, Unit::None) if x.is_finite() => Ok(*x),
            ExprKind::Neg(e) => Ok(-scalar(&e.kind)?),
            _ => Err("expected a finite number in the field's stated units".into()),
        }
    }
    fn string(v: &ExprKind) -> Result<String, String> {
        match v {
            ExprKind::Str(s) if !s.is_empty() => Ok(s.clone()),
            _ => Err("expected a nonempty quoted name, selector or path".into()),
        }
    }
    let part = string(take("part")?)?;
    let domain = string(take("domain")?)?;
    let fixed = string(take("fixed")?)?;
    let loaded = string(take("loaded")?)?;
    let e = scalar(take("young_mpa")?)?;
    let nu = scalar(take("poisson")?)?;
    let h = scalar(take("size_mm")?)?;
    let ExprKind::Tuple(components) = take("force_n")? else {
        return Err("force_n requires three components".into());
    };
    let [x, y, z] = components.as_slice() else {
        return Err("force_n requires three components".into());
    };
    let force = Vec3::new(scalar(&x.kind)?, scalar(&y.kind)?, scalar(&z.kind)?);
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
        && force.length() > 0.)
    {
        return Err("invalid material, force, or element sizes".into());
    }
    Ok(Study {
        part,
        domain,
        fixed,
        loaded,
        refine,
        h,
        local_h,
        e,
        nu,
        force,
        probe,
    })
}

fn vtk(mesh: &Mesh, field: &ResultField) -> String {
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
    writeln!(
        s,
        "CELL_DATA {}\nSCALARS axial_stress_MPa double 1\nLOOKUP_TABLE default",
        mesh.cells.len()
    )
    .unwrap();
    for v in &field.axial_mpa {
        writeln!(s, "{v}").unwrap();
    }
    s
}

fn run(path: &Path, inspect: bool, output: Option<&Path>) -> Result<String, String> {
    let study = read(&fs::read_to_string(path).map_err(|e| e.to_string())?)?;
    let part = path.parent().unwrap_or(Path::new(".")).join(&study.part);
    let src = fs::read_to_string(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    evaluate(&study, &src, part.parent(), inspect, output)
}

fn evaluate(
    study: &Study,
    src: &str,
    dir: Option<&Path>,
    inspect: bool,
    output: Option<&Path>,
) -> Result<String, String> {
    let mut asks = vec![study.fixed.clone(), study.loaded.clone()];
    asks.extend(study.refine.clone());
    asks.extend(study.probe.as_ref().map(|p| p.wall.clone()));
    let opts = Options {
        asks,
        dir: dir.map(Path::to_owned),
        ..Default::default()
    };
    let (run, cache) = forge_lang::run(src, opts, Default::default());
    if !run.ok() {
        return Err(format!("part evaluation: {:?}", run.errors));
    }
    let body = if study.domain == "solid" {
        if run.solids.len() != 1 || run.asm.is_some() || !run.sheets.is_empty() {
            return Err(
                "solid domain requires one authored solid; select a folded sheet by name for inspection"
                    .into(),
            );
        }
        run.body.as_ref()
    } else {
        run.sheets
            .iter()
            .find(|s| s.id == study.domain)
            .and_then(|s| s.folded.as_ref())
    }
    .ok_or_else(|| format!("unavailable physical domain {}", study.domain))?;
    let mass = forge_topo::mass::mass(body).map_err(|e| format!("domain mass properties: {e}"))?;
    let mut areas = Vec::new();
    let mut names = Vec::new();
    let mut report = format!("part {}\ndomain {}\n", study.part, study.domain);
    let labels = ["fixed", "loaded"]
        .into_iter()
        .chain(study.refine.as_ref().map(|_| "refine"))
        .chain(study.probe.as_ref().map(|_| "probe"));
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
    if inspect {
        return Ok(report);
    }
    if study.domain != "solid" {
        return Err("folded sheet inspection available; shell solve is unimplemented".into());
    }
    let (mesh, probe) = prism::mesh(study, &cache, body, &names)?;
    let field = forge_fea::solve(&mesh, study.e, study.nu, study.force)?;
    if (areas[1] - field.loaded_area).abs() > 1e-8 * areas[1] {
        return Err("loaded mesh area disagrees with the selected CAD faces".into());
    }
    if (field.volume - mass.volume).abs() > 1e-3 * mass.volume {
        return Err(
            "mesh volume differs from the evaluated CAD volume by more than 0.1%; refine the mesh".into(),
        );
    }
    writeln!(report, "Tet10 elements {}", mesh.cells.len()).unwrap();
    writeln!(report, "nodes {}", mesh.points.len()).unwrap();
    writeln!(report, "CAD volume mm3 {:.9}", mass.volume).unwrap();
    writeln!(report, "mesh volume mm3 {:.9}", field.volume).unwrap();
    writeln!(report, "loaded area mm2 {:.9}", field.loaded_area).unwrap();
    writeln!(report, "mean loaded displacement mm {:?}", field.mean_loaded_u).unwrap();
    writeln!(report, "reaction N {:?}", field.reaction).unwrap();
    writeln!(report, "moment imbalance N mm {:?}", field.moment_error).unwrap();
    writeln!(report, "free residual N {:.6e}", field.free_residual_n).unwrap();
    if let Some((centre, samples)) = probe {
        let stress = forge_fea::sample_axial(&mesh, &field, study.e, study.nu, study.force, &samples)?;
        writeln!(
            report,
            "probe centre mm {:?}\nprobe mean axial stress MPa {:.9}",
            centre,
            stress.iter().sum::<f64>() / stress.len() as f64
        )
        .unwrap();
    }
    if let Some(out) = output {
        if out.extension().is_none_or(|e| e != "vtk") {
            return Err("--vtk output requires .vtk extension".into());
        }
        fs::write(out, vtk(&mesh, &field)).map_err(|e| e.to_string())?;
    }
    Ok(report)
}

pub fn command(args: &[String]) -> ExitCode {
    let result = match args {
        [p] => run(Path::new(p), false, None),
        [p, flag] if flag == "--inspect" => run(Path::new(p), true, None),
        [p, flag, out] if flag == "--vtk" => run(Path::new(p), false, Some(Path::new(out))),
        _ => Err("usage: forgecad fea STUDY.fg [--inspect | --vtk RESULT.vtk]".into()),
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

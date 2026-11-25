//! End-to-end fixtures run through the same study and part readers as the CLI.
#![cfg(not(target_os = "wasi"))]

use std::{fs, path::PathBuf, process::Command};
const STUDY: &str = include_str!("../../../examples/machined/bracket_fea.fg");
const BRACKET: &str = include_str!("../../../examples/machined/bracket.fg");
struct Project(PathBuf);
impl Project {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("forgecad-fea-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn write(&self, path: &str, src: &str) {
        fs::write(self.0.join(path), src).unwrap();
    }
    fn run(&self, args: &[&str]) -> Result<String, String> {
        let out = Command::new(env!("CARGO_BIN_EXE_forgecad"))
            .current_dir(&self.0)
            .args(["fea", "study.fg"])
            .args(args)
            .output()
            .unwrap();
        if out.status.success() {
            Ok(String::from_utf8(out.stdout).unwrap())
        } else {
            Err(String::from_utf8(out.stderr).unwrap())
        }
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn xyz(s: &str) -> [f64; 3] {
    s.split_whitespace()
        .map(|w| w.parse::<f64>().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}
#[test]
fn tension_bar_matches_displacement_and_stress_at_every_exported_location() {
    let p = Project::new("bar");
    p.write(
        "bracket.fg",
        r#"
sketch plan(on: xy) { outline = poly([(0,0),(40,0),(40,5),(0,5)]) }
plate = extrude(plan, 4)
"#,
    );
    let study = STUDY
        .split("refine =")
        .next()
        .unwrap()
        .replace("[9]", "[3]")
        .replace("0.30", "0")
        .replace("size_mm = 10", "size_mm = 4");
    p.write("study.fg", &study);
    let out = p.run(&["--vtk", "bar.vtk"]).unwrap();
    assert!(out.contains("loaded area mm2 20.000000000"));
    let vtk = fs::read_to_string(p.0.join("bar.vtk")).unwrap();
    let lines = vtk.lines().collect::<Vec<_>>();
    let find = |key: &str| lines.iter().position(|l| l.starts_with(key)).unwrap();
    let coords = &lines[find("POINTS ") + 1..find("CELLS ")];
    let disp = &lines[find("VECTORS displacement") + 1..find("CELL_DATA ")];
    assert_eq!(coords.len(), disp.len());
    // nu=0 makes the exact uniaxial field compatible with a fully fixed end.
    let sigma = 1000. / 20.;
    for (&point, &u) in coords.iter().zip(disp) {
        let [x, _, _] = xyz(point);
        let [ux, uy, uz] = xyz(u);
        assert!((ux - x * sigma / 210000.).abs() < 1e-12 && uy.abs() < 1e-12 && uz.abs() < 1e-12);
    }
    for s in &lines[find("LOOKUP_TABLE ") + 1..] {
        assert!((s.parse::<f64>().unwrap() - sigma).abs() < 1e-8);
    }
}

#[test]
fn bracket_remeshes_and_probe_follows_the_named_bore() {
    let p = Project::new("bracket");
    p.write("bracket.fg", BRACKET);
    p.write("study.fg", STUDY);
    let initial = p.run(&["--vtk", "before.vtk"]).unwrap();
    assert!(initial.contains("loaded area mm2 420.000000000") && initial.contains("y: 25.0, z: 7.0"));
    let count = |s: &str| {
        s.lines()
            .find_map(|l| l.strip_prefix("Tet10 elements "))
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    p.write("study.fg", &STUDY.replace("local_mm = 2", "local_mm = 1"));
    assert!(count(&p.run(&[]).unwrap()) > count(&initial));
    p.write("study.fg", STUDY);
    p.write(
        "bracket.fg",
        &BRACKET.replace("shared bore = 10", "shared bore = 11"),
    );
    let edit = p.run(&[]).unwrap();
    assert!(edit.contains("y: 25.5, z: 7.0"));
    p.write("bracket.fg", BRACKET);
    assert_eq!(initial, p.run(&["--vtk", "after.vtk"]).unwrap());
    assert_eq!(
        fs::read(p.0.join("before.vtk")).unwrap(),
        fs::read(p.0.join("after.vtk")).unwrap()
    );
    p.write("study.fg", &STUDY.replace("bore_h.wall", "missing.wall"));
    assert!(p.run(&[]).unwrap_err().contains("selection missing.wall"));
    p.write("study.fg", STUDY);
    p.write("bracket.fg", &BRACKET.replace("depth: thru", "depth: 4"));
    assert!(p.run(&[]).unwrap_err().contains("plain through-holes"));
}
#[test]
fn folded_sheet_resolves_in_presence_of_its_unfold() {
    let p = Project::new("sheet");
    p.write(
        "bracket.fg",
        include_str!("../../../examples/rack18u/panels/hinge_bracket.fg"),
    );
    let study = STUDY
        .split("refine =")
        .next()
        .unwrap()
        .replace("\"solid\"", "\"leg\"")
        .replace("plate.side(plan.outline[9])", "leg.bottom")
        .replace("plate.side(plan.outline[1])", "vert.bottom");
    p.write("study.fg", &study);
    let result = p.run(&["--inspect"]).unwrap();
    assert!(result.contains("loaded vert.bottom: 1 face(s)"));
    assert!(p.run(&[]).unwrap_err().contains("shell solve is unimplemented"));
}

#[test]
fn transverse_tip_load_matches_slender_beam_deflection() {
    let p = Project::new("cantilever");
    p.write(
        "bracket.fg",
        r#"
sketch plan(on: xy) { outline = poly([(0,0),(40,0),(40,4),(0,4)]) }
plate = extrude(plan, 4)
"#,
    );
    let study = STUDY
        .split("refine =")
        .next()
        .unwrap()
        .replace("[9]", "[3]")
        .replace("0.30", "0")
        .replace("size_mm = 10", "size_mm = 3")
        .replace("(1000, 0, 0)", "(0, 0, -1)");
    p.write("study.fg", &study);
    let report = p.run(&[]).unwrap();
    let line = report
        .lines()
        .find(|s| s.starts_with("mean loaded displacement mm"))
        .unwrap();
    let (_, z) = line.split_once("z: ").unwrap();
    let z = z.trim_end_matches(" }").parse::<f64>().unwrap();
    // Beam theory omits transverse shear. Compare the face mean to its slender-beam limit.
    let inertia = 4. * 4. * 4. * 4. / 12.;
    let beam = -40. * 40. * 40. / (3. * 210000. * inertia);
    assert!((z / beam - 1.).abs() < 0.01);
}

const CYLINDER: &str = include_str!("../../../examples/structural/pressure_cylinder.fg");
const CYLINDER_STUDY: &str = include_str!("../../../examples/structural/pressure_cylinder_study.fg");
const POCKET: &str = include_str!("../../../examples/structural/filleted_pocket.fg");
const POCKET_STUDY: &str = include_str!("../../../examples/structural/filleted_pocket_study.fg");
fn scalar(report: &str, key: &str) -> f64 {
    report
        .lines()
        .find_map(|l| l.strip_prefix(key))
        .unwrap()
        .parse()
        .unwrap()
}

// Relative discrete L2 errors, comparing each node and each actual Tet10 centre
// with the independent open-ended Lamé solution at the same physical coordinates.
fn cylinder_field_errors(vtk: &str) -> [f64; 3] {
    let lines = vtk.lines().collect::<Vec<_>>();
    let find = |key: &str| lines.iter().position(|l| l.starts_with(key)).unwrap();
    let points = lines[find("POINTS ") + 1..find("CELLS ")]
        .iter()
        .map(|l| xyz(l))
        .collect::<Vec<_>>();
    let displacements = &lines[find("VECTORS ") + 1..find("CELL_DATA ")];
    let cells = &lines[find("CELLS ") + 1..find("CELL_TYPES ")];
    let tensors = &lines[find("TENSORS stress_MPa") + 1..];
    assert_eq!(cells.len() * 3, tensors.len());
    assert_eq!(points.len(), displacements.len());
    let (a, b, nu, e) = (10. / 3., 4000. / 3., 0.3, 210000.);
    let mut error = [0.; 3];
    let mut reference = [0.; 3];
    for (&[x, y, z], &line) in points.iter().zip(displacements) {
        let scale = ((1. - nu) * a + (1. + nu) * b / (x * x + y * y)) / e;
        for (v, exact) in xyz(line)
            .into_iter()
            .zip([x * scale, y * scale, -2. * nu * a * z / e])
        {
            error[0] += (v - exact) * (v - exact);
            reference[0] += exact * exact;
        }
    }
    for (&cell, stress) in cells.iter().zip(tensors.as_chunks::<3>().0) {
        let mut x = 0.;
        let mut y = 0.;
        for (j, index) in cell.split_whitespace().skip(1).enumerate() {
            let [px, py, _] = points[index.parse::<usize>().unwrap()];
            let shape = if j < 4 { -0.125 } else { 0.25 };
            x += shape * px;
            y += shape * py;
        }
        let r2 = x * x + y * y;
        let [xx, xy, _] = xyz(stress[0]);
        let [yx, yy, _] = xyz(stress[1]);
        assert_eq!(xy, yx);
        let radial = (x * x * xx + y * y * yy + 2. * x * y * xy) / r2;
        let hoop = (y * y * xx + x * x * yy - 2. * x * y * xy) / r2;
        for (j, res, exact) in [(1, radial, a - b / r2), (2, hoop, a + b / r2)] {
            error[j] += (res - exact) * (res - exact);
            reference[j] += exact * exact;
        }
    }
    std::array::from_fn(|j| (error[j] / reference[j]).sqrt())
}

#[test]
fn curved_pressure_and_component_restraints_reproduce_lame_fields() {
    let p = Project::new("lame");
    p.write("pressure_cylinder.fg", CYLINDER);
    let mut coarse = [f64::INFINITY; 3];
    for size in ["4", "2.25"] {
        p.write(
            "study.fg",
            &CYLINDER_STUDY.replace("size_mm = 4", &format!("size_mm = {size}")),
        );
        let report = p.run(&["--vtk", "sol.vtk"]).unwrap();
        let errors = cylinder_field_errors(&fs::read_to_string(p.0.join("sol.vtk")).unwrap());
        for (error, limit) in errors.into_iter().zip(coarse) {
            assert!(error < limit, "{errors:?}");
        }
        coarse = errors;
        let exact = (10. * (1. - 0.3) * 10. / 3. + (1. + 0.3) * (4000. / 3.) / 10.) / 210000.;
        assert!((scalar(&report, "mean inward displacement mm ") / exact - 1.).abs() < 0.001);
    }
    assert!(
        coarse[0] < 0.0002 && coarse[1] < 0.015 && coarse[2] < 0.002,
        "{coarse:?}"
    );
}

#[test]
fn filleted_blind_floor_and_fillet_selection_survive_radius_edit() {
    let p = Project::new("filleted-pocket");
    p.write("study.fg", POCKET_STUDY);
    for blend in [2., 3.] {
        p.write(
            "filleted_pocket.fg",
            &POCKET.replace("shared blend = 2", &format!("shared blend = {blend}")),
        );
        let report = p.run(&[]).unwrap();
        let area = std::f64::consts::PI * (10. - blend) * (10. - blend) / 4.;
        assert!((scalar(&report, "loaded area mm2 ") / area - 1.).abs() < 0.001);
        assert!(scalar(&report, "mean inward displacement mm ") > 0.);
    }
    p.write("study.fg", &POCKET_STUDY.replace("prof.back", "prof.wall"));
    assert!(p.run(&[]).unwrap_err().contains("axial restraint requires"));
}

#[test]
fn closed_bore_pressure_opens_the_bracket_without_a_net_force() {
    let p = Project::new("bore-pressure");
    p.write("bracket.fg", BRACKET);
    let study = STUDY
        .replace("force_n = (1000, 0, 0)", "pressure_mpa = 10")
        .replace(
            "loaded = \"plate.side(plan.outline[1])\"",
            "loaded = \"bore_h.wall\"",
        );
    p.write("study.fg", &study);
    let report = p.run(&[]).unwrap();
    assert!(report.contains("fixed plate.side") && scalar(&report, "mean inward displacement mm ") > 0.);
    let reaction = report
        .lines()
        .find_map(|l| l.strip_prefix("reaction N Vec3 { "))
        .unwrap();
    for component in reaction.trim_end_matches(" }").split(", ") {
        let v = component.split_once(": ").unwrap().1.parse::<f64>().unwrap();
        assert!(v.abs() < 1e-7);
    }
    let first = scalar(&report, "probe mean von Mises stress MPa ");
    p.write(
        "study.fg",
        &study.replace("pressure_mpa = 10", "pressure_mpa = 20"),
    );
    let second = scalar(&p.run(&[]).unwrap(), "probe mean von Mises stress MPa ");
    assert!(first > 0. && (second / first - 2.).abs() < 1e-8);
}

#[test]
fn sensitivity_preserves_completed_levels_when_mesh_budget_is_reached() {
    let p = Project::new("refinement");
    p.write("pressure_cylinder.fg", CYLINDER);
    p.write("study.fg", CYLINDER_STUDY);
    let report = p.run(&["--refine", "stress", "3"]).unwrap();
    assert!(report.contains("mean probe hoop stress") && report.contains("change reversed direction"));
    // Use a slender section whose angular cap triggers on the second refinement.
    p.write(
        "pressure_cylinder.fg",
        &CYLINDER
            .replace("shared inner = 10", "shared inner = 499")
            .replace("shared outer = 20", "shared outer = 500")
            .replace("shared height = 6", "shared height = 1"),
    );
    let no_probe = CYLINDER_STUDY.split("probe_wall =").next().unwrap();
    p.write("study.fg", no_probe);
    let partial = p.run(&["--refine", "displacement", "3"]).unwrap_err();
    assert!(
        partial.contains("1  4.00000")
            && partial.contains("stopped at level 2")
            && partial.contains("mesh budget"),
        "{partial}"
    );
}

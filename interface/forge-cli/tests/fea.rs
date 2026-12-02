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
#[ignore = "slow tier: a whole native and STEP study, past the 2 s budget; fea-verify.yml runs it in release"]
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
    let blind = p.run(&[]).unwrap();
    assert!(blind.contains("mesher unstructured"));
    assert!(blind.contains("probe centre mm Vec3 { x: 35.0, y: 25.0, z: 12.0 }"));
    // The 4 mm pocket restores 10 mm of material below the original radius-5 bore.
    let expected = scalar(&initial, "CAD volume mm3 ") + 250. * std::f64::consts::PI;
    assert!((scalar(&blind, "CAD volume mm3 ") - expected).abs() < 1e-7);
    assert!((scalar(&blind, "mesh volume mm3 ") - expected).abs() < 0.01);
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
    p.write("study.fg", &study.replace("vert.bottom", "bore_cut.faces"));
    assert!(
        p.run(&["--inspect"])
            .unwrap()
            .contains("1 face(s), 48.430792 mm2")
    );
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
    let displacements = &lines[find("VECTORS ") + 1..find("TENSORS recovered_stress")];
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
    let baseline = scalar(&p.run(&[]).unwrap(), "Tet10 elements ");
    p.write("study.fg", &format!("{CYLINDER_STUDY}\ncircumferential_mm = 8\n"));
    let angular = scalar(&p.run(&[]).unwrap(), "Tet10 elements ");
    assert_eq!(angular * 2., baseline);
    assert!(
        p.run(&["--refine", "displacement", "2"])
            .unwrap()
            .contains("circumferential_mm")
    );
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

#[test]
fn vm25_internal_pressure_matches_published_targets_at_the_reported_nodes() {
    check_vm25(
        "vm25",
        include_str!("../../../examples/structural/vm25/internal_pressure.fg"),
        0.03,
        60.,
    );
}

#[test]
#[ignore = "full 10,152-element VM25 verification"]
fn vm25_through_wall_refinement_matches_the_radial_stress_target() {
    check_vm25(
        "vm25-fine",
        include_str!("../../../examples/structural/vm25/refined_pressure.fg"),
        0.003,
        4.,
    );
}

fn check_vm25(name: &str, study: &str, radial_tolerance: f64, zero_tolerance: f64) {
    let p = Project::new(name);
    p.write(
        "cylinder.fg",
        include_str!("../../../examples/structural/vm25/cylinder.fg"),
    );
    p.write("study.fg", study);
    let report = p.run(&["--vtk", "vm25.vtk"]).unwrap();
    assert!(report.contains("coupled_z body.side(prof.section[2])"));
    let vtk = fs::read_to_string(p.0.join("vm25.vtk")).unwrap();
    let lines = vtk.lines().collect::<Vec<_>>();
    let index = |s: &str| lines.iter().position(|l| l.starts_with(s)).unwrap();
    let points = lines[index("POINTS ") + 1..index("CELLS ")]
        .iter()
        .map(|l| xyz(l))
        .collect::<Vec<_>>();
    let displacement = index("VECTORS ") + 1;
    let stress = index("TENSORS recovered_stress") + 1;
    let mut top_z = None;
    for (i, &[_, _, z]) in points.iter().enumerate() {
        if (z - 25.4).abs() < 1e-10 {
            let uz = xyz(lines[displacement + i])[2];
            assert!(uz < 0.);
            assert_eq!(*top_z.get_or_insert(uz), uz);
        }
    }
    assert!(top_z.is_some());
    let psi_to_mpa = 0.006894757293168;
    for (r, radial, hoop) in [(4., -30000., 50000.), (6., -7778., 27778.), (8., 0., 20000.)] {
        let i = points
            .iter()
            .position(|&[x, y, z]| (x - r * 25.4).abs() < 1e-9 && y == 0. && z == 0.)
            .unwrap();
        let rr = xyz(lines[stress + 3 * i])[0] / psi_to_mpa;
        let tt = xyz(lines[stress + 3 * i + 1])[1] / psi_to_mpa;
        assert!(
            (rr - radial).abs() < (radial_tolerance * radial.abs()).max(zero_tolerance),
            "r {r}, radial {rr}"
        );
        assert!((tt / hoop - 1.).abs() < 0.002, "r {r}, hoop {tt}");
        if r == 4. {
            assert!((xyz(lines[displacement + i])[0] / 25.4 / 0.0078666 - 1.).abs() < 0.001);
        }
    }
}

const HINGE: &str = include_str!("../../../examples/rack18u/panels/hinge_bracket.fg");
const BOLT: &str = include_str!("../../../examples/rack18u/hw/iso7380_m6x12.fg");
const ASSEMBLY: &str = r#"assembly
bracket = part("bracket.fg", body: "leg", ground: true, at: pose(at: (13, 25, 87), z: (0, 0, -1), x: (-1, 0, 0)))
for i in 0..2 {
  bolt = part("bolt.fg")
  screw_joint = slider(bolt.head, bracket.scr[i])
}
spacer = part("bolt.fg")
pin = part("bolt.fg")
seat = fastened(spacer.head, bracket.pin)
carrier = fastened(pin.head, spacer.tip)
"#;
const HINGE_STUDY: &str = r#"structural
assembly = "assembly.fg"
occurrence = "bracket"
domain = "leg"
supports = [("screw_joint[0]", "scr[0]", "bolt[0].head"), ("screw_joint[1]", "scr[1]", "bolt[1].head")]
support_bores = "screws.faces"
load = ("seat", "pin", "spacer.head")
load_bore = "bore_cut.faces"
load_carrier = "pin"
carrier_joint = ("carrier", "head", "spacer.tip")
axis_tolerance_mm = 0.01
"#;

#[test]
fn hinge_bindings_follow_revisions_and_refuse_stale_connections() {
    let p = Project::new("hinge-revision");
    p.write("bolt.fg", BOLT);
    p.write("bracket.fg", HINGE);
    p.write("assembly.fg", ASSEMBLY);
    p.write("study.fg", HINGE_STUDY);
    let inspect = || p.run(&["--inspect"]);
    let original = inspect().unwrap();
    assert_eq!(
        original
            .lines()
            .filter(|line| line.starts_with("support "))
            .count(),
        2
    );
    assert!(original.contains("carrier pin.head"));
    assert!(original.contains("diameter 8.200000 mm, area 48.430792 mm2"));
    assert_eq!(
        original
            .matches("diameter 6.600000 mm, area 38.980882 mm2")
            .count(),
        2
    );
    assert!(p.run(&[]).unwrap_err().contains("require --inspect"));

    fs::create_dir(p.0.join("baseline")).unwrap();
    for name in ["assembly.fg", "bolt.fg", "bracket.fg", "study.fg"] {
        fs::copy(p.0.join(name), p.0.join("baseline").join(name)).unwrap();
    }
    let compare = || p.run(&["--compare", "baseline/study.fg"]);
    let moved = HINGE.replace("bore = circle((0, 0)", "bore = circle((2, 0)");
    p.write("bracket.fg", &moved);
    assert!(inspect().unwrap_err().contains("axis offset 2.000000 mm"));
    p.write("bracket.fg", &moved.replace("c0 = pt(0, 0)", "c0 = pt(2, 0)"));
    assert!(inspect().unwrap().contains("carrier pin.head"));
    let diff = compare().unwrap();
    assert!(diff.contains("changed load seat") && diff.contains("changed carrier"));
    assert!(diff.contains("unchanged support screw_joint[1]"));
    p.write("bracket.fg", &HINGE.replace("flat.gap = 60", "flat.gap = 90"));
    assert_eq!(original, inspect().unwrap());
    assert_eq!(
        compare()
            .unwrap()
            .lines()
            .filter(|s| s.starts_with("unchanged "))
            .count(),
        4
    );

    p.write(
        "assembly.fg",
        &ASSEMBLY.replace("bracket.scr[i])", "bracket.scr[i], along: 2)"),
    );
    assert!(
        compare()
            .unwrap()
            .lines()
            .any(|l| l == "changed support screw_joint[0]")
    );
    p.write(
        "assembly.fg",
        &ASSEMBLY.replace("bracket.scr[i])", "bracket.scr[i], suppressed: true)"),
    );
    assert!(inspect().unwrap_err().contains("suppressed joint screw_joint[0]"));
    p.write(
        "assembly.fg",
        &ASSEMBLY.replace(
            "bolt = part(\"bolt.fg\")",
            "bolt = part(\"bolt.fg\", reference: true)",
        ),
    );
    assert!(inspect().unwrap_err().contains("reference occurrence bolt[0]"));
    p.write("assembly.fg", ASSEMBLY);
    p.run(&["--preview", "preview.png"]).unwrap();
    let preview = fs::read(p.0.join("preview.png")).unwrap();
    assert!(preview.starts_with(b"\x89PNG\r\n\x1a\n"));
    p.write(
        "study.fg",
        &HINGE_STUDY.replace("screw_joint[1]", "missing_joint"),
    );
    assert!(inspect().unwrap_err().contains("missing joint missing_joint"));
    p.write("study.fg", &HINGE_STUDY.replace("bolt[1].head", "bolt[0].head"));
    assert!(inspect().unwrap_err().contains("no longer connects"));
    p.write(
        "study.fg",
        &HINGE_STUDY.replace("axis_tolerance_mm = 0.01", "axis_tolerance_mm = 100"),
    );
    assert!(inspect().unwrap_err().contains("multiple coaxial faces"));
    p.write("study.fg", HINGE_STUDY);
    p.write(
        "assembly.fg",
        &ASSEMBLY.replace(
            "fastened(pin.head, spacer.tip)",
            "fastened(pin.head, bolt[0].tip)",
        ),
    );
    assert!(inspect().unwrap_err().contains("no longer connects"));
    p.write("study.fg", &HINGE_STUDY.replace("spacer.tip", "bolt[0].tip"));
    assert!(
        inspect()
            .unwrap_err()
            .contains("load carrier pin.head: no bore axis parallel")
    );
}

#[test]
fn connection_audit_reports_faults_and_rechecks_only_affected_bore_studies() {
    let p = Project::new("connection-audit");
    let manifest = "structural\nassembly = \"assembly.fg\"\nstudies = [\"bearing.fg\", \"other.fg\"]\n";
    p.write("study.fg", manifest);
    p.write("assembly.fg", ASSEMBLY);
    p.write("bracket.fg", HINGE);
    p.write("bolt.fg", BOLT);
    p.write("bearing.fg", HINGE_STUDY);
    p.write("other.fg", HINGE_STUDY);
    let baseline = p.0.join("baseline");
    fs::create_dir(&baseline).unwrap();
    for file in [
        "assembly.fg",
        "bracket.fg",
        "bolt.fg",
        "bearing.fg",
        "other.fg",
        "study.fg",
    ] {
        fs::copy(p.0.join(file), baseline.join(file)).unwrap();
    }
    let compare = || p.run(&["--connections", "--compare", "baseline/study.fg"]);
    let list = p.run(&["--connections", "--list"]).unwrap();
    assert!(list.contains("4 resolved joints/constraints") && list.contains("2 passed geometry studies"));
    let unchanged = compare().unwrap();
    assert!(
        unchanged.contains("reused study bearing.fg") && unchanged.contains("reused study other.fg"),
        "{unchanged}"
    );

    let with_spare = ASSEMBLY.replacen(
        "assembly\n",
        "assembly\nspare = part(\"bolt.fg\", ground: true, at: pose(at: (90, 0, 0)))\n",
        1,
    );
    p.write("assembly.fg", &with_spare);
    let addition = compare().unwrap();
    assert!(
        addition.contains("reused study bearing.fg") && addition.contains("reused study other.fg"),
        "{addition}"
    );
    p.write("assembly.fg", ASSEMBLY);

    // A project can keep its study definitions in a different directory from the assembly.
    fs::create_dir(p.0.join("studies")).unwrap();
    p.write(
        "studies/nested.fg",
        &HINGE_STUDY.replace("assembly.fg", "../assembly.fg"),
    );
    p.write("study.fg", &manifest.replace("bearing.fg", "studies/nested.fg"));
    assert!(
        p.run(&["--connections"])
            .unwrap()
            .contains("2 passed geometry studies")
    );
    p.write("study.fg", manifest);
    let broken = HINGE_STUDY
        .replace("screw_joint[0]", "gone_a")
        .replace("screw_joint[1]", "gone_b");
    p.write("bearing.fg", &broken);
    let issues = compare().unwrap_err();
    assert!(issues.contains("missing joint gone_a") && issues.contains("missing joint gone_b"));
    assert!(issues.contains("reused study other.fg") && issues.contains("1 issue rows"));

    p.write("baseline/bearing.fg", &broken);
    p.write("bearing.fg", HINGE_STUDY);
    let repair = compare().unwrap();
    assert!(repair.contains("repaired study bearing.fg") && repair.contains("rechecked study bearing.fg"));
    assert!(repair.contains("reused study other.fg"));

    // Endpoints have the same world frames after this geometry-only edit.
    p.write(
        "bracket.fg",
        &HINGE.replace("bore = circle((0, 0)", "bore = circle((2, 0)"),
    );
    let drift = compare().unwrap_err();
    assert_eq!(drift.matches("bore axis offset 2.000000 mm").count(), 2);
    assert!(!drift.contains("reused study"));
    p.write("bracket.fg", HINGE);
    p.write(
        "assembly.fg",
        &ASSEMBLY.replace(
            "bolt = part(\"bolt.fg\")",
            "bolt = part(\"bolt.fg\", reference: true)",
        ),
    );
    let refs = p.run(&["--connections", "--list"]).unwrap_err();
    assert!(refs.contains("reference-only joint screw_joint[0]") && refs.contains("2 issue rows"));
    // Without an FEA requirement a suppressed CAD joint is an explicit exclusion.
    p.write(
        "study.fg",
        &ASSEMBLY.replace("bracket.scr[i])", "bracket.scr[i], suppressed: true)"),
    );
    let inventory = p.run(&["--connections", "--list"]).unwrap();
    assert!(inventory.contains("2 suppressed") && inventory.contains("suppressed joint screw_joint[0]"));
    p.write(
        "study.fg",
        &ASSEMBLY.replace("seat = fastened", "new_seat = fastened"),
    );
    let renamed = p
        .run(&["--connections", "--compare", "baseline/assembly.fg"])
        .unwrap();
    assert!(renamed.contains("added joint new_seat") && renamed.contains("removed joint seat"));
}

const SHELL_PART: &str = include_str!("../../../examples/structural/shell_plate.fg");
const SHELL_STUDY: &str = include_str!("../../../examples/structural/shell_plate_study.fg");

#[test]
fn shell_deck_tracks_the_named_cut_through_a_revision_on_a_rotated_plate() {
    use std::collections::{BTreeMap, BTreeSet};
    let project = Project::new("shell-deck");
    project.write(
        "study.fg",
        &SHELL_STUDY.replace("min_quality = 0.18", "min_quality = 0"),
    );
    let base = SHELL_PART.replace("on: xy", "on: yz");
    let revision = base.replace("sketch pierce", "sketch extra(on: plate.top) { o = circle((10, 10), 2) }\nother = cutout(extra, wall: plate)\nsketch pierce")
        .replace("shared bore_r = 4", "shared bore_r = 5");
    for (part, radius, holes) in [(&base, 4_f64, 1), (&revision, 5., 2)] {
        project.write("shell_plate.fg", part);
        let report = project.run(&["--shell-deck", "plate.inp"]).unwrap();
        assert!(report.contains(&format!("holes {holes}\n")), "{report}");
        let deck = fs::read_to_string(project.0.join("plate.inp")).unwrap();
        assert!(deck.ends_with("*SHELL SECTION, ELSET=SHEET, MATERIAL=STOCK\n2\n"));
        let mut nodes = BTreeMap::new();
        let mut triangles = Vec::new();
        let mut cut = BTreeSet::new();
        let mut section = "";
        for line in deck.lines() {
            if line.starts_with('*') {
                section = line;
                continue;
            }
            let mut fields = line.split(',').map(str::trim);
            match section {
                "*NODE" => {
                    let id: usize = fields.next().unwrap().parse().unwrap();
                    let xyz: Vec<f64> = fields.map(|s| s.parse().unwrap()).collect();
                    assert_eq!(xyz.len(), 3);
                    assert!((xyz[0] + 1.).abs() < 1e-12);
                    assert!(nodes.insert(id, (xyz[1], xyz[2])).is_none());
                }
                "*ELEMENT, TYPE=S3, ELSET=SHEET" => {
                    let tri: Vec<usize> = fields.skip(1).map(|s| s.parse().unwrap()).collect();
                    triangles.push(<[usize; 3]>::try_from(tri).unwrap());
                }
                "*NSET, NSET=CUT_clearance" => cut.extend(fields.map(|s| s.parse::<usize>().unwrap())),
                _ => {}
            }
        }
        let mut edges = BTreeMap::new();
        let mut area = 0.;
        for [a, b, c] in triangles {
            let [p, q, r] = [a, b, c].map(|v| nodes[&v]);
            let signed = ((q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)) / 2.;
            assert!(signed > 0., "inverted shell");
            area += signed;
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        let cad_area =
            60. * 32. - std::f64::consts::PI * (radius * radius + if holes == 2 { 4. } else { 0. });
        assert!((area / cad_area - 1.).abs() < 0.001);
        let distance_to_cut = |x: f64, y: f64| {
            let (dx, dy) = (x - 30., y - 16.);
            (dx * dx + dy * dy).sqrt()
        };
        let mut rim_edges = 0;
        for ((a, b), uses) in edges {
            assert!(uses == 1 || uses == 2);
            if uses == 1 && cut.contains(&a) {
                assert!(cut.contains(&b));
                let (x, y) = nodes[&a];
                assert!((distance_to_cut(x, y) - radius).abs() < 1e-10);
                let (qx, qy) = nodes[&b];
                let mid_radius = distance_to_cut((x + qx) / 2., (y + qy) / 2.);
                assert!(radius - mid_radius <= 0.01 + 1e-12);
                rim_edges += 1;
            }
        }
        assert_eq!(rim_edges, cut.len());
        assert!(rim_edges >= 32);
    }
}

#[test]
fn shell_acceptance_refuses_invalid_features_and_preserves_the_last_valid_deck() {
    let p = Project::new("shell-refusals");
    p.write("shell_plate.fg", SHELL_PART);
    p.write("study.fg", SHELL_STUDY);
    let export = || p.run(&["--shell-deck", "plate.inp"]);
    let good = export().unwrap();
    assert_eq!(good, p.run(&["--inspect"]).unwrap());
    let original = fs::read(p.0.join("plate.inp")).unwrap();
    for (study, reason) in [
        (SHELL_STUDY.replace("0.18", "0.99999"), "failed acceptance"),
        (SHELL_STUDY.replace("0.001", "0.00000001"), "failed acceptance"),
        (
            SHELL_STUDY.replace("clearance", "plate"),
            "complete inner contour",
        ),
        (
            SHELL_STUDY.replace("clearance", "absent_feature"),
            "did not resolve",
        ),
        (format!("{SHELL_STUDY}\nsmooth_passes = 2.4\n"), "smooth_passes"),
    ] {
        p.write("study.fg", &study);
        let err = export().unwrap_err();
        assert!(err.contains(reason), "{err}");
        assert_eq!(original, fs::read(p.0.join("plate.inp")).unwrap());
    }
    p.write("study.fg", SHELL_STUDY);
    p.write(
        "shell_plate.fg",
        &format!(
            "{SHELL_PART}\nside = flange(plate.edge(plan.outline[0]), height: 12, position: \"outside\")\n"
        ),
    );
    assert!(export().unwrap_err().contains("flat wall"));
    p.write("shell_plate.fg", &format!("{SHELL_PART}\nsketch recess(on: plate.top) {{ o = circle((10, 10), 2) }}\npocket = cut(recess.o, 1)\n"));
    let err = export().unwrap_err();
    assert!(err.contains("OrdinaryOnSheet") && err.contains("pocket"), "{err}");

    assert_eq!(original, fs::read(p.0.join("plate.inp")).unwrap());
}

const HINGE_SHELL: &str = include_str!("../../../examples/structural/rack_hinge_shell_study.fg");
const HINGE_PART: &str = include_str!("../../../examples/rack18u/panels/hinge_bracket.fg");

#[test]
fn folded_rack_hinge_preserves_pin_and_four_screw_rims_across_gauge_and_bore_edits() {
    use std::collections::{BTreeMap, BTreeSet};
    let project = Project::new("rack-hinge-shell");
    let study = HINGE_SHELL.replace("../rack18u/panels/hinge_bracket.fg", "part.fg");
    project.write("study.fg", &study);
    for (t, diameter) in [(1.88, 8.2), (2.08, 9.2)] {
        let src = HINGE_PART
            .replace("t2 = 1.88", &format!("t2 = {t}"))
            .replace("d_pin = 8.2", &format!("d_pin = {diameter}"));
        project.write("part.fg", &src);
        let report = project.run(&["--shell-deck", "hinge.inp"]).unwrap();
        assert!(report.contains("walls 2\nbends 1\n") && report.contains("holes 5\n"));
        let deck = fs::read_to_string(project.0.join("hinge.inp")).unwrap();
        let mut nodes = BTreeMap::new();
        let mut sets = BTreeMap::<String, BTreeSet<usize>>::new();
        let mut edges = BTreeMap::new();
        let mut section = "";
        let mut cells = 0;
        for line in deck.lines() {
            if line.starts_with('*') {
                section = line;
                continue;
            }
            let fields: Vec<_> = line.split(',').map(str::trim).collect();
            if section == "*NODE" {
                let id = fields[0].parse::<usize>().unwrap();
                nodes.insert(id, [1, 2, 3].map(|i| fields[i].parse::<f64>().unwrap()));
            } else if let Some(set) = section.strip_prefix("*NSET, NSET=") {
                sets.entry(set.into())
                    .or_default()
                    .extend(fields.iter().map(|v| v.parse::<usize>().unwrap()));
            } else if section.starts_with("*ELEMENT,") {
                let [a, b, c] = [1, 2, 3].map(|i| fields[i].parse::<usize>().unwrap());
                cells += 1;
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let uses = edges.entry((u.min(v), u.max(v))).or_insert([0; 2]);
                    uses[usize::from(u > v)] += 1;
                }
            }
        }
        assert_eq!(nodes.len() as i64 - edges.len() as i64 + cells, 1 - 5);
        let mut boundary = BTreeSet::new();
        for ((a, b), uses) in edges {
            match uses {
                [1, 1] => {}
                [0, 1] | [1, 0] => {
                    boundary.extend([a, b]);
                }
                _ => panic!("incorrect edge incidence"),
            }
        }
        let declared: BTreeSet<_> = ["OUTER", "CUT_bore_cut", "CUT_screws"]
            .into_iter()
            .flat_map(|n| sets[n].iter().copied())
            .collect();
        assert_eq!(boundary, declared);
        // The part dimensions place the wall tangencies at y = 21 - t - inside radius
        // and z = inside radius. Check each interior arc row against this independent circle.
        let mid_radius = 1.6 + t / 2.;
        let mut arc_nodes = 0;
        for &[_, y, z] in nodes.values() {
            if (z + t / 2.).abs() < 1e-8 || (y - (21. - t / 2.)).abs() < 1e-8 {
                continue;
            }
            let dy = y - (21. - t - 1.6);
            let dz = z - 1.6;
            assert!(dy > 0. && dz < 0. && ((dy * dy + dz * dz).sqrt() - mid_radius).abs() < 1e-8);
            arc_nodes += 1;
        }
        assert!(arc_nodes > 10);
        for id in &sets["CUT_bore_cut"] {
            let [x, y, z] = nodes[id];
            assert!((z + t / 2.).abs() < 1e-8 && ((x * x + y * y).sqrt() - diameter / 2.).abs() < 1e-8);
        }
        let mut screw_counts = [0; 4];
        for id in &sets["CUT_screws"] {
            let [x, y, z] = nodes[id];
            assert!((y - (21. - t / 2.)).abs() < 1e-8);
            let quadrant = usize::from(x > 0.) + 2 * usize::from(z > 28.92);
            let dx = x.abs() - 12.;
            let dz = z - if z > 28.92 { 36.92 } else { 20.92 };
            assert!(((dx * dx + dz * dz).sqrt() - 3.3).abs() < 1e-8);
            screw_counts[quadrant] += 1;
        }
        assert!(screw_counts.iter().all(|n| *n >= 32));
    }
}

#[test]
fn folded_shell_refuses_wrong_source_or_uncertified_geometry_before_export() {
    let p = Project::new("folded-shell-refusals");
    p.write("part.fg", HINGE_PART);
    let study = HINGE_SHELL.replace("../rack18u/panels/hinge_bracket.fg", "part.fg");
    p.write("study.fg", &study);
    let export = || p.run(&["--shell-deck", "deck.inp"]);
    export().unwrap();
    let saved = fs::read(p.0.join("deck.inp")).unwrap();
    for (invalid, reason) in [
        (study.replace("\"vert\"", "\"screws\""), "skin"),
        (study.replace("[\"screws\"]", "[\"bogus\"]"), "did not resolve"),
        (study.replace("[\"screws\"]", "[\"leg\"]"), "exterior"),
        (study.replace("0.001", "0.0000001"), "failed acceptance"),
        (study.replace("0.1\n", "0.99999\n"), "failed acceptance"),
    ] {
        p.write("study.fg", &invalid);
        let err = export().unwrap_err();
        assert!(err.contains(reason), "{err}");
        assert_eq!(saved, fs::read(p.0.join("deck.inp")).unwrap());
    }
    let flat = SHELL_PART.to_owned();
    let hem = format!(
        "{flat}\nside = hem(plate.edge(plan.outline[0]), kind: \"rolled\", r: 3, angle: 90deg, length: 6)\n"
    );
    p.write("part.fg", &hem);
    p.write(
        "study.fg",
        &SHELL_STUDY
            .replace("shell_plate.fg", "part.fg")
            .replace("sheet = \"plate\"", "sheet = \"plate\"\nbend_feature = \"side\""),
    );
    let err = export().unwrap_err();
    assert!(err.contains("hems"), "{err}");
    assert_eq!(saved, fs::read(p.0.join("deck.inp")).unwrap());
}

#[test]
fn folded_shell_keeps_relief_trims_for_both_bend_directions_and_a_split_band() {
    let p = Project::new("bend-relief");
    let study = r#"structural
part = "part.fg"
sheet = "base"
bend_feature = "up"
size_mm = 3
max_chord_mm = 0.01
young_mpa = 210000
poisson = 0.3
"#;
    p.write("study.fg", study);
    let blank = r#"sketch plan(on: xy) { outline = poly([(0,0),(40,0),(40,18),(40,30),(0,30)]) }
base = sheet(plan, t: 2, r: 2, bend: kfactor(ratio(0.4)))
"#;
    let area = |report: &str| -> f64 {
        report
            .lines()
            .find_map(|l| l.strip_prefix("mesh area "))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    for side in ["up", "down"] {
        let mut areas = Vec::new();
        for depth in [4.5, 5.5] {
            p.write("part.fg",&format!("{blank}up = flange(base.edge(plan.outline[1]), height: 25, measure: \"inner\", side: \"{side}\", relief: rect(2,{depth}))\n"));
            let report = p.run(&["--inspect"]).unwrap();
            areas.push(area(&report));
        }
        // Increasing a single rectangular relief's depth by 1 mm removes width × 1 mm.
        assert!((areas[0] - areas[1] - 2.).abs() < 1e-8);
    }
    let slot = "sketch slot_s(on: base.top) { opening = rect(corner: (35, 8), size: (6, 2)) }\npierce = cutout(slot_s, wall: base, crosses_bend: true)\n";
    p.write("part.fg",&format!("{blank}up = flange(base.edge(plan.outline[1]), height: 25, measure: \"inner\", relief: rect(2,4.5))\n{slot}"));
    let report = p.run(&["--shell-deck", "split.inp"]).unwrap();
    assert!(report.contains("holes 1\n"));
    assert!(
        fs::read_to_string(p.0.join("split.inp"))
            .unwrap()
            .contains("NSET=LOOP_1")
    );
}

#[path = "fea/assembly_case.rs"]
mod assembly_case;
#[path = "fea/assembly_mesh.rs"]
mod assembly_mesh;
#[path = "fea/deck_readback.rs"]
mod deck_readback;
#[path = "fea/geometric_selection.rs"]
mod geometric_selection;
#[path = "fea/shell_cases.rs"]
mod shell_cases;
#[path = "fea/slotted_channel.rs"]
mod slotted_channel;

#[test]
fn load_scales_match_independent_cold_force_cases_including_reversal() {
    let p = Project::new("scales-force");
    p.write("bracket.fg", BRACKET);
    let study = STUDY.replace("(1000, 0, 0)", "(1000, -120, 27)");
    p.write("study.fg", &study);
    let scaled = p.run(&["--load-scales", "0.5, -1, 2"]).unwrap();
    assert_eq!(fs::read_to_string(p.0.join("study.fg")).unwrap(), study);
    let mut expected = String::new();
    for (factor, load) in [
        ("0.5", "(500, -60, 13.5)"),
        ("-1", "(-1000, 120, -27)"),
        ("2", "(2000, -240, 54)"),
    ] {
        p.write("study.fg", &study.replace("(1000, -120, 27)", load));
        expected.push_str(&format!("load scale {factor}\n"));
        expected.push_str(&p.run(&[]).unwrap());
    }
    assert!(expected.contains("probe mean axial stress MPa"));
    assert_eq!(scaled, expected);
}

#[test]
fn load_scales_match_cold_curved_pressure_cases_with_coupled_axes() {
    let p = Project::new("scales-pressure");
    p.write("pressure_cylinder.fg", CYLINDER);
    let study = format!("{CYLINDER_STUDY}\ncoupled_z = \"body.side(prof.section[2])\"\n");
    p.write("study.fg", &study);
    let scaled = p.run(&["--load-scales", "0.5,1,2"]).unwrap();
    let timed = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(&p.0)
        .args(["fea", "study.fg", "--load-scales", "0.5,1,2", "--timings"])
        .output()
        .unwrap();
    assert!(timed.status.success());
    assert_eq!(timed.stdout, scaled.as_bytes());
    let timings = String::from_utf8(timed.stderr).unwrap();
    assert_eq!(
        timings.matches("operator assembly and factorization ms").count(),
        1
    );
    assert_eq!(timings.matches("load solve and field recovery ms").count(), 3);
    let mut expected = String::new();
    for (factor, pressure) in [("0.5", 5), ("1", 10), ("2", 20)] {
        p.write(
            "study.fg",
            &study.replace("pressure_mpa = 10", &format!("pressure_mpa = {pressure}")),
        );
        expected.push_str(&format!("load scale {factor}\n"));
        expected.push_str(&p.run(&[]).unwrap());
    }
    assert!(expected.contains("coupled_z ") && expected.contains("probe hoop stress MPa"));
    assert_eq!(scaled, expected);
}

#[test]
fn load_scales_use_the_prism_pressure_boundary_and_stress_probe() {
    let p = Project::new("scales-bore-pressure");
    p.write("bracket.fg", BRACKET);
    let study = include_str!("../../../examples/structural/bracket_pressure_study.fg")
        .replace("../machined/bracket.fg", "bracket.fg");
    p.write("study.fg", &study);
    let scaled = p.run(&["--load-scales", "3,1"]).unwrap();
    let base = p.run(&[]).unwrap();
    p.write(
        "study.fg",
        &study.replace("pressure_mpa = 10", "pressure_mpa = 30"),
    );
    let triple = p.run(&[]).unwrap();
    assert!(triple.contains("probe mean von Mises stress MPa"));
    assert_eq!(scaled, format!("load scale 3\n{triple}load scale 1\n{base}"));
}

#[test]
fn load_scales_reject_empty_nonfinite_and_invalid_physical_loads() {
    let p = Project::new("scales-invalid");
    p.write("study.fg", STUDY);
    p.write("bracket.fg", BRACKET);
    for list in [
        "", "0", "-0", "1,", "0.5,,1", "NaN", "inf", "1e999", "1,foo", "1e308", "1e-320",
    ] {
        assert!(
            p.run(&["--load-scales", list])
                .unwrap_err()
                .contains("load scale"),
            "{list}"
        );
    }
    p.write("study.fg", CYLINDER_STUDY);
    p.write("pressure_cylinder.fg", CYLINDER);
    for list in ["1,-1", "1e308"] {
        assert!(
            p.run(&["--load-scales", list])
                .unwrap_err()
                .contains("positive finite scaled pressure")
        );
    }
}

#[test]
fn named_solid_cases_solve_and_export_the_selected_physical_load() {
    let p = Project::new("named-solid-cases");
    p.write("bracket.fg", BRACKET);
    let named = include_str!("../../../examples/structural/bracket_cases.fg")
        .replace("../machined/bracket.fg", "bracket.fg");
    let pressure = include_str!("../../../examples/structural/bracket_pressure_study.fg")
        .replace("../machined/bracket.fg", "bracket.fg");
    for (name, original, card) in [
        ("pull", STUDY, "*CLOAD"),
        ("bearing", pressure.as_str(), "*DLOAD"),
    ] {
        p.write("study.fg", original);
        let reference = p.run(&["--vtk", "reference.vtk"]).unwrap();
        p.write("study.fg", &named);
        let case_report = p.run(&["--case", name, "--vtk", "selected.vtk"]).unwrap();
        assert_eq!(case_report, format!("solid case {name}\n{reference}"));
        assert_eq!(
            fs::read(p.0.join("selected.vtk")).unwrap(),
            fs::read(p.0.join("reference.vtk")).unwrap()
        );
        p.run(&["--case", name, "--solid-deck", "selected.inp"]).unwrap();
        assert!(
            fs::read_to_string(p.0.join("selected.inp"))
                .unwrap()
                .lines()
                .any(|line| line == card)
        );
        assert_eq!(fs::read_to_string(p.0.join("study.fg")).unwrap(), named);
    }
    assert!(
        p.run(&["--case", "absent", "--inspect"])
            .unwrap_err()
            .contains("unknown solid case")
    );
    assert!(
        p.run(&["--inspect-faces"])
            .unwrap()
            .starts_with("solid case pull\n")
    );
    let old = fs::read(p.0.join("selected.inp")).unwrap();
    p.write(
        "study.fg",
        &named.replace("bore_h.wall\", pressure_mpa", "missing.wall\", pressure_mpa"),
    );
    let error = p
        .run(&["--case", "bearing", "--solid-deck", "selected.inp"])
        .unwrap_err();
    assert!(error.contains("bearing") && error.contains("missing.wall"));
    assert_eq!(fs::read(p.0.join("selected.inp")).unwrap(), old);
}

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

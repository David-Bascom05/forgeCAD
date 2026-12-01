//! Independent CAD-area oracles: run feature-based solids and their real exported STEP
//! through the normal study reader without asking the volume mesher to construct a mesh.
use super::{BRACKET, Project};
use std::{f64::consts::PI, process::Command};

fn study(part: &str, fixed: &str, loaded: &str) -> String {
    format!(
        "structural\npart = \"{part}\"\ndomain = \"solid\"\nfixed = \"{fixed}\"\nloaded = \"{loaded}\"\npressure_mpa = 4\nyoung_mpa = 70000\npoisson = 0.3\nsize_mm = 4\n"
    )
}

fn check(project: &Project, part: &str, fixed: &str, loaded: &str, expected: [f64; 2]) -> String {
    project.write("study.fg", &study(part, fixed, loaded));
    let report = project.run(&["--inspect-faces"]).unwrap();
    for ((label, selector), value) in [("fixed", fixed), ("loaded", loaded)].into_iter().zip(expected) {
        let line = report
            .lines()
            .find(|s| s.starts_with(&format!("{label} {selector}:")))
            .unwrap();
        let area = line
            .split("face(s), ")
            .nth(1)
            .unwrap()
            .strip_suffix(" mm2")
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((area - value).abs() < 2e-6, "{line}, expected {value}");
    }
    report
}

fn step(project: &Project) {
    let export = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(&project.0)
        .args(["export", "native.fg", "ap214", "-o", "part.step"])
        .output()
        .unwrap();
    assert!(
        export.status.success(),
        "{}",
        String::from_utf8_lossy(&export.stderr)
    );
    project.write("imported.fg", "part = import(\"part.step\")\n");
}

#[test]
fn geometric_selectors_bind_same_material_after_step_roundtrip() {
    let project = Project::new("geometric-face-roundtrip");
    let chamfered = format!("{BRACKET}\nlip = chamfer(edges(of: bore_h, crease: \"convex\"), 1)\n");
    let models = [
        // A notch separates two coplanar, same-facing rim patches. Only the patch
        // containing the supplied point carries the load or restraint.
        (
            BRACKET,
            "plane_at(0,1,0,24,45,7)",
            "cylinder_at(0,0,-1,5,38,22,7)",
            [8. * 14., 2. * PI * 5. * 14.],
        ),
        (
            chamfered.as_str(),
            "plane_at(0,1,0,24,45,7)",
            "cylinder_at(0,0,-1,5,38,22,7)",
            [8. * 14., 2. * PI * 5. * 12.],
        ),
        // The fillet trims the blind pocket floor to radius 8 and starts its vertical
        // wall at z=6. These are areas of the actual trimmed face, not its support.
        (
            include_str!("../../../../examples/structural/filleted_pocket.fg"),
            "plane_at(0,0,1,3,2,4)",
            "cylinder_at(0,0,1,10,6,8,9)",
            [PI * 8. * 8., 2. * PI * 10. * 6.],
        ),
        (
            include_str!("../../../../examples/structural/general_solid/housing.fg"),
            "plane_at(-1,0,0,0,13,12)",
            "plane_at(0,0,1,6,15,8)",
            [16. * 24. - PI * 2. * 2., 11. * 12.],
        ),
    ];
    for (source, fixed, load, areas) in models {
        project.write("native.fg", source);
        step(&project);
        for part in ["native.fg", "imported.fg"] {
            check(&project, part, fixed, load, areas);
        }
    }
}

#[test]
fn geometric_selectors_refuse_voids_rims_wrong_side_and_stale_size() {
    let project = Project::new("geometric-stale");
    project.write("native.fg", BRACKET);
    step(&project);
    let clamp = "plane_at(0,1,0,24,45,7)";
    for part in ["native.fg", "imported.fg"] {
        for (selector, reason) in [
            ("plane_at(0,0,1,35,18,14)", "no trimmed face"), // inside the through-bore
            ("plane_at(0,0,-1,4,4,14)", "no trimmed face"),  // outward sign matters
            ("cylinder_at(0,0,1,5,38,22,15)", "no trimmed face"),
            ("cylinder_at(0,0,1,5,38,22,14)", "trim edge"),
            ("cylinder_at(0,0,1,6,38,22,7)", "no trimmed face"),
            ("plane_at(0,0,0,4,4,14)", "invalid geometric selection"),
            ("cylinder_at(0,0,1,5,nan,22,7)", "invalid geometric selection"),
            (clamp, "overlap"),
        ] {
            project.write("study.fg", &study(part, clamp, selector));
            let error = project.run(&["--inspect-faces"]).unwrap_err();
            assert!(error.contains(reason), "{part}: {selector}: {error}");
        }
    }
}

#[test]
fn connected_split_patches_bind_across_planar_and_cylindrical_seams() {
    let project = Project::new("split-geometric-faces");
    let model = "sketch base(on: xy) { box = rect(corner: (0,0), size: (20,10)) }
rail = extrude(base, 8)
sides = splitface(faces: rail.end, by: offset(yz,9))
sketch hole_pos(on: xy) { center = pt(14,5) }
bore = hole(at: hole_pos.center, d: 4, depth: thru, flip: true)
ring = splitface(faces: bore.wall, by: offset(xy,4))";
    project.write("native.fg", model);
    step(&project);
    let top = "plane_at(0,0,1,4,5,8)";
    let wall = "cylinder_at(0,0,1,2,15.2,6.6,3)";
    let areas = [200. - 4. * PI, 2. * PI * 2. * 8.];
    let native = check(&project, "native.fg", top, wall, areas);
    assert_eq!(native.matches("2 face(s)").count(), 2, "{native}");
    // Import may coalesce the halves. The physical patch and both areas survive.
    check(&project, "imported.fg", top, wall, areas);
    check(&project, "native.fg", "rail.end", wall, areas);
}

fn measure(report: &str, prefix: &str) -> f64 {
    report
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap()
        .parse()
        .unwrap()
}

fn balance(report: &str, volume: f64, area: f64, reaction: [f64; 3]) {
    assert!(report.contains("mesher unstructured"), "{report}");
    assert!((measure(report, "CAD volume mm3 ") - volume).abs() < 1e-7);
    assert!((measure(report, "mesh volume mm3 ") - volume).abs() < 1e-7);
    assert!((measure(report, "loaded area mm2 ") - area).abs() < 1e-7);
    let values = report
        .lines()
        .find_map(|r| r.strip_prefix("reaction N Vec3 { "))
        .unwrap()
        .strip_suffix(" }")
        .unwrap()
        .split(", ")
        .map(|axis| axis.split_once(": ").unwrap().1.parse::<f64>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(values.len(), 3);
    for (a, b) in values.into_iter().zip(reaction) {
        assert!((a - b).abs() < 1e-6, "{report}");
    }
    assert!(measure(report, "free residual N ") < 1e-6, "{report}");
}

#[test]
fn blind_pocket_transmits_lateral_force() {
    let pull = blind_pocket("pocket-pull", "pull");
    balance(&pull, POCKET_VOLUME, 24. * 16., [-120., 0., 0.]);
}

#[test]
fn blind_pocket_transmits_floor_pressure() {
    let floor = blind_pocket("pocket-floor", "floor");
    balance(&floor, POCKET_VOLUME, 11. * 12., [0., 0., 4. * 11. * 12.]);
    assert!(measure(&floor, "mean inward displacement mm ") > 0.);
}

/// 36 x 24 x 16 stock less an 11 x 12 x 8 blind pocket, leaving the 1 mm side wall.
const POCKET_VOLUME: f64 = 36. * 24. * 16. - 11. * 12. * 8.;

/// The example pocket study's case `case`, solved (one solve a test, for the time budget).
fn blind_pocket(tag: &str, case: &str) -> String {
    let p = Project::new(tag);
    p.write(
        "blind_pocket.fg",
        include_str!("../../../../examples/structural/general_solid/blind_pocket.fg"),
    );
    p.write(
        "study.fg",
        include_str!("../../../../examples/structural/general_solid/blind_pocket_study.fg"),
    );
    p.run(&["--case", case, "--vtk", &format!("{case}.vtk")]).unwrap()
}

#[test]
fn finite_width_ramp_sustains_inclined_pressure_before_and_after_step() {
    let p = Project::new("ramp-tractions");
    p.write(
        "native.fg",
        include_str!("../../../../examples/structural/general_solid/ramp.fg"),
    );
    step(&p);
    let recipe = include_str!("../../../../examples/structural/general_solid/ramp_study.fg");
    let volume = 24. * 12. * 10. - 0.5 * 16. * 8. * 7.;
    let area = (16.0_f64 * 16.0 + 8.0 * 8.0).sqrt() * 7.;
    for size in [8, 6] {
        let mut deflection: Option<f64> = None;
        for part in ["native.fg", "imported.fg"] {
            p.write(
                "study.fg",
                &recipe
                    .replace("ramp.fg", part)
                    .replace("size_mm = 8", &format!("size_mm = {size}")),
            );
            let solid = p.run(&["--vtk", "ramp.vtk"]).unwrap();
            // Separate horizontal/vertical force resultants from the plane's projected areas.
            balance(&solid, volume, area, [4. * 8. * 7., 0., 4. * 16. * 7.]);
            let d = measure(&solid, "mean inward displacement mm ");
            assert!(d > 0.);
            if let Some(a) = deflection {
                // STEP can reorder face topology. Compare its physical response to the authored
                // part well inside the observed ~1% change between the two discretizations.
                assert!((d - a).abs() < 0.002 * d, "native vs STEP at {size} mm");
            }
            deflection = Some(d);
        }
    }
}

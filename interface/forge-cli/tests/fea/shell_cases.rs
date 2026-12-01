//! Read the standalone solver cards and integrate the loads independently of the writer.
use super::{Project, SHELL_PART, SHELL_STUDY};
use std::{collections::BTreeMap, fs};

const CASES: &str = r#"static_cases = {
    pull: {fixed_translations: ["@outer"], rim_forces: [{on: "clearance", total_n: (3, -0.000000000019, -100)}]},
    shear: {fixed_translations: ["@outer"], rim_forces: [{on: "clearance", total_n: (20, 0, 0)}]}
}"#;
fn study() -> String {
    format!(
        "{}\n{CASES}\n",
        SHELL_STUDY
            .lines()
            .filter(|l| !l.starts_with("hole_feature") && !l.starts_with("min_quality"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

#[test]
fn grouped_rim_forces_follow_revised_holes_and_conserve_each_component_and_moment() {
    let project = Project::new("authored-shell-case");
    project.write("study.fg", &study());
    for second_x in [39, 47] {
        let part = SHELL_PART.replace(
            "bore = circle((width / 2, height / 2), bore_r)",
            &format!("bore = circle((13, 10), bore_r)\n second = circle(({second_x}, 22), 2)"),
        );
        project.write("shell_plate.fg", &part);
        let export = |case| {
            project.run(&["--case-deck", case, "case.inp"]).unwrap();
            fs::read_to_string(project.0.join("case.inp")).unwrap()
        };
        let deck = export("pull");
        let mut section = "";
        let mut points = BTreeMap::new();
        let mut triangles = vec![];
        let mut forces = BTreeMap::new();
        for line in deck.lines() {
            if line.starts_with('*') {
                section = line;
                continue;
            }
            let data: Vec<_> = line.split(',').map(str::trim).collect();
            match section {
                "*NODE" => {
                    points.insert(
                        data[0].parse::<usize>().unwrap(),
                        [1, 2, 3].map(|i| data[i].parse::<f64>().unwrap()),
                    );
                }
                "*ELEMENT, TYPE=S3, ELSET=SHEET" => {
                    triangles.push([1, 2, 3].map(|i| data[i].parse::<usize>().unwrap()))
                }
                "*CLOAD" => {
                    assert!(data[2].len() <= 20);
                    let node = data[0].parse::<usize>().unwrap();
                    let dof = data[1].parse::<usize>().unwrap() - 1;
                    let f = forces.entry(node).or_insert([0.; 3]);
                    assert_eq!(f[dof], 0.);
                    f[dof] = data[2].parse::<f64>().unwrap();
                }
                "*BOUNDARY" => assert_eq!(data, ["OUTER", "1", "3"]),
                _ => {}
            }
        }
        // Discover both bore rims from free triangle edges and their CAD centers/radii.
        let distance = |dx: f64, dy: f64| (dx * dx + dy * dy).sqrt();
        let mut edges = BTreeMap::new();
        for [a, b, c] in triangles {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                *edges.entry((i.min(j), i.max(j))).or_insert(0) += 1;
            }
        }
        let mut weights = BTreeMap::new();
        let mut centroid = [0.; 3];
        let mut length = 0.;
        for ((i, j), n) in edges {
            let a = points[&i];
            let b = points[&j];
            let inside_rim = [(13., 10., 4.), (second_x as f64, 22., 2.)]
                .iter()
                .any(|&(x, y, r)| {
                    [a, b]
                        .iter()
                        .all(|p| (distance(p[0] - x, p[1] - y) - r).abs() < 1e-8)
                });
            if n != 1 || !inside_rim {
                continue;
            }
            let l = distance(a[0] - b[0], a[1] - b[1]);
            length += l;
            for k in 0..3 {
                centroid[k] += l * (a[k] + b[k]) / 2.;
            }
            for node in [i, j] {
                *weights.entry(node).or_insert(0.) += l / 2.;
            }
        }
        assert!(length > 37. && length < 38.);
        assert!(weights.keys().eq(forces.keys()));
        let total = [3., -1.9e-11, -100.];
        let mut moment = [0.; 3];
        for (&id, f) in &forces {
            let p = points[&id];
            for k in 0..3 {
                let expected = total[k] * weights[&id] / length;
                assert!((f[k] / expected - 1.).abs() < 1e-11);
                let u = (k + 1) % 3;
                let v = (k + 2) % 3;
                moment[k] += p[u] * f[v] - p[v] * f[u];
            }
        }
        for (k, calculated) in moment.iter().enumerate() {
            let u = (k + 1) % 3;
            let v = (k + 2) % 3;
            let expected = (centroid[u] * total[v] - centroid[v] * total[u]) / length;
            assert!((calculated - expected).abs() < 1e-8);
        }
        let shear = export("shear");
        let cards = shear.split_once("*CLOAD\n").unwrap().1.split('*').next().unwrap();
        assert!(cards.lines().all(|l| l.split(',').nth(1).unwrap().trim() == "1"));
        assert_eq!(shear.matches("*END STEP").count(), 1);
    }
}

#[test]
fn invalid_cases_preserve_last_successful_deck() {
    let project = Project::new("static-case-refusals");
    let original = study();
    project.write("study.fg", &original);
    project.write("shell_plate.fg", SHELL_PART);
    let export = |name| project.run(&["--case-deck", name, "case.inp"]);
    export("pull").unwrap();
    let path = project.0.join("case.inp");
    let saved = fs::read(&path).unwrap();
    assert!(export("typo").unwrap_err().contains("unknown static case"));
    for (from, to, reason) in [
        ("@outer", "clearance", "restrained node"),
        ("[\"@outer\"]", "[\"@outer\",\"@outer\"]", "overlapping supports"),
        ("on: \"clearance\"", "on: \"deleted\"", "did not resolve"),
        ("total_n: (20, 0, 0)", "total_n: (0, 0, 0)", "zero rim force"),
        (
            "total_n: (20, 0, 0)",
            "total_n: (1, 5e-324, 0)",
            "unrepresentable rim force",
        ),
        (
            "on: \"clearance\"",
            "on: \"clearance\", on: \"clearance\"",
            "duplicate rim force field",
        ),
    ] {
        project.write("study.fg", &original.replace(from, to));
        let e = export("pull").unwrap_err();
        assert!(e.contains(reason), "{e}");
        assert!(project.run(&["--inspect"]).is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
    }
}

#[test]
fn opposed_rim_forces_preserve_the_small_residual_in_every_order() {
    let project = Project::new("opposed-rims");
    project.write("shell_plate.fg", SHELL_PART);
    let export = |loads: &[&str]| {
        let forces = loads
            .iter()
            .map(|f| format!("{{on: \"clearance\", total_n: ({f},0,0)}}"))
            .collect::<Vec<_>>()
            .join(",");
        project.write("study.fg",&format!("{SHELL_STUDY}\nstatic_cases = {{axial: {{fixed_translations: [\"@outer\"], rim_forces: [{forces}]}}}}\n"));
        project.run(&["--case-deck", "axial", "case.inp"]).unwrap();
        fs::read_to_string(project.0.join("case.inp")).unwrap()
    };
    let expected = export(&["1"]);
    for values in [
        ["1e20", "1", "-1e20"],
        ["-1e20", "1", "1e20"],
        ["1", "-1e20", "1e20"],
        ["-1e20", "1e20", "1"],
    ] {
        assert_eq!(export(&values), expected);
    }
    let balanced = export(&["1e20", "-1e20"]);
    assert!(balanced.contains("*STATIC\n") && !balanced.contains("*CLOAD"));
}

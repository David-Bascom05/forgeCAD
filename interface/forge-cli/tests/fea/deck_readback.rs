use super::{Project, SHELL_PART, SHELL_STUDY};
use std::process::Command;

fn check(project: &Project, name: &str) -> Result<String, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_forgecad"))
        .current_dir(&project.0)
        .args(["fea", name, "--check-deck"])
        .output()
        .unwrap();
    if output.status.success() {
        Ok(String::from_utf8(output.stdout).unwrap())
    } else {
        Err(String::from_utf8(output.stderr).unwrap())
    }
}

fn vector(report: &str, label: &str) -> [f64; 3] {
    let line = report
        .lines()
        .find_map(|line| line.trim().strip_prefix(label))
        .unwrap();
    line.trim_matches(['(', ')'])
        .split(',')
        .map(|v| v.trim().parse::<f64>().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

#[test]
fn standalone_case_readback_follows_the_serialized_geometry_and_loads() {
    let p = Project::new("readback-case");
    p.write("study.fg",&format!("{SHELL_STUDY}\nstatic_cases = {{tilt: {{fixed_translations: [\"@outer\"], rim_forces: [{{on: \"clearance\", total_n: (3, 4, -5)}}]}}}}\n"));
    for center_x in [30., 37.] {
        p.write(
            "shell_plate.fg",
            &SHELL_PART.replace("width / 2, height / 2", &format!("{center_x}, 16")),
        );
        let exported = p.run(&["--case-deck", "tilt", "model.inp"]).unwrap();
        let read = check(&p, "model.inp").unwrap();
        assert!(read.contains("physical rims 2\n") && read.contains("shell thickness 2 mm"));
        for label in ["resultant N ", "moment about origin N mm "] {
            let (expected, actual) = (vector(&exported, label), vector(&read, label));
            for i in 0..3 {
                assert!((expected[i] - actual[i]).abs() < 1e-9, "{read}");
            }
        }
        let force = vector(&read, "resultant N ");
        let moment = vector(&read, "moment about origin N mm ");
        assert_eq!(force, [3., 4., -5.]);
        assert!((moment[2] - (center_x * 4. - 16. * 3.)).abs() < 1e-8, "{read}");
        let path = p.0.join("model.inp");
        let good = std::fs::read_to_string(&path).unwrap();
        let (head, rim) = good.split_once("*NSET, NSET=OUTER\n").unwrap();
        let (first, rest) = rim.split_once('\n').unwrap();
        assert_eq!(first.split(',').count(), 16);
        p.write(
            "long-set.inp",
            &format!("{head}*NSET, NSET=OUTER\n{first},{rest}"),
        );
        assert!(
            check(&p, "long-set.inp")
                .unwrap_err()
                .contains("16 identifiers per line")
        );
    }
}

// Hand-authored ring at z=1 mm. Node 6 is at (1,-1,1) in the global frame.
const RING: &str = "*HEADING
ForgeCAD shell static case (mm, N, MPa)
*NODE
1,-2,-2,1
2,2,-2,1
3,2,2,1
4,-2,2,1
5,-1,-1,1
6,1,-1,1
7,1,1,1
8,-1,1,1
*ELEMENT, TYPE=S3, ELSET=Plate
1,1,2,6
2,1,6,5
3,2,3,7
4,2,7,6
5,3,4,8
6,3,8,7
7,4,1,5
8,4,5,8
*NSET, NSET=Outer
1,2,3,4
*NSET, NSET=Rim
5,6,7,8
*MATERIAL, NAME=Steel
*ELASTIC
210000,0.3
*SHELL SECTION, ELSET=Plate, MATERIAL=STEEL
1
*BOUNDARY
OUTER,1,3
*STEP
*STATIC
*CLOAD
6,1,3
6,2,4
6,3,-5
*NODE PRINT, NSET=Rim
U
*NODE PRINT, NSET=OUTER, TOTALS=ONLY
RF
*END STEP
";

#[test]
fn deck_reader_reports_known_wrench_and_diagnoses_altered_solver_semantics() {
    let p = Project::new("readback-ring");
    p.write("ring.inp", RING);
    let read = check(&p, "ring.inp").unwrap();
    assert_eq!(vector(&read, "resultant N "), [3., 4., -5.]);
    assert_eq!(vector(&read, "moment about origin N mm "), [1., 8., 7.]);
    // A numeric first field on *BOUNDARY can be a node ID, including a
    // 10-digit prefix on a longer name. All references agree on the same name.
    p.write(
        "ambiguous.inp",
        &RING
            .replace("Outer", "1234567890rim")
            .replace("OUTER", "1234567890RIM"),
    );
    assert!(
        check(&p, "ambiguous.inp")
            .unwrap_err()
            .contains("must start with an ASCII letter")
    );
    let changes = [
        ("mm, N, MPa", "m, N, Pa", "declaring mm, N, MPa"),
        ("TYPE=S3", "TYPE=S4", "unsupported element type"),
        ("TYPE=S3", "TYPE=S3,OFFSET=1", "unsupported option"),
        ("1,-2,-2,1", "2,-2,-2,1", "duplicate node"),
        ("5,-1,-1,1", "5,NaN,-1,1", "solver real"),
        ("1,1,2,6", "11,1,2,600", "references missing node"),
        ("1,1,2,6", "2,1,2,6", "duplicate element"),
        ("1,1,2,6", "1,1,1,6", "degenerate S3"),
        ("1,1,2,6", "1,2,1,6", "incoherently oriented"),
        ("1,2,3,4\n*NSET", "1,2,3\n*NSET", "partial rim"),
        ("5,6,7,8\n*MATERIAL", "5,5,7,8\n*MATERIAL", "duplicate node"),
        (
            "5,6,7,8\n*MATERIAL",
            "5,6,7,80\n*MATERIAL",
            "references missing node",
        ),
        ("210000,0.3", "0,0.3", "invalid isotropic"),
        (
            "MATERIAL=STEEL",
            "MATERIAL=UNKNOWN",
            "unknown element set or material",
        ),
        (
            "ELSET=Plate, MATERIAL",
            "ELSET=Other, MATERIAL",
            "unknown element set or material",
        ),
        (
            "MATERIAL=STEEL\n1",
            "MATERIAL=STEEL\n0",
            "nonpositive shell thickness",
        ),
        ("OUTER,1,3", "OUTER,1,6", "fixed translational DOFs"),
        ("OUTER,1,3", "UNDEFINED,1,3", "unknown support node set"),
        ("6,1,3\n6,2,4", "2,1,3\n6,2,4", "restrained node"),
        ("6,1,3\n6,2,4", "100,1,3\n6,2,4", "references missing node"),
        ("6,2,4\n6,3,-5", "6,1,4\n6,3,-5", "duplicate CLOAD"),
        ("6,3,-5", "6,3,-1.2345678901234567e-10", "solver real"),
        ("6,3,-5", "6,3,-1e-999", "solver real"),
        ("6,3,-5", "6,4,-5", "unsupported CLOAD degree"),
        (
            "*NODE PRINT, NSET=Rim",
            "*NODE PRINT, NSET=UNKNOWN",
            "unknown output node set",
        ),
        ("NSET=Rim\nU", "NSET=Rim\nRF", "rim displacement output"),
        (
            "NSET=OUTER, TOTALS=ONLY\nRF",
            "NSET=Rim, TOTALS=ONLY\nRF",
            "output coverage",
        ),
        ("*STATIC", "*DYNAMIC", "expected *STATIC"),
        (
            "*END STEP",
            "*INCLUDE, INPUT=other.inp\n*END STEP",
            "expected *END STEP",
        ),
        ("*END STEP", "*END STEP\n*STEP", "trailing card"),
    ];
    for (from, to, error) in changes {
        assert!(RING.contains(from), "{from}");
        p.write("ring.inp", &RING.replacen(from, to, 1));
        let diagnostic = check(&p, "ring.inp").unwrap_err();
        assert!(
            diagnostic.contains(error) && diagnostic.contains(" line "),
            "{from} => {to}: {diagnostic}"
        );
    }
}

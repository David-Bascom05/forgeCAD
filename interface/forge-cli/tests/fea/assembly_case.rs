use super::Project;
use std::{fs, path::Path};

fn fixture(name: &str) -> Project {
    let project = Project::new(name);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural/seam_plate");
    for file in fs::read_dir(source).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), project.0.join(file.file_name())).unwrap();
    }
    project
}

#[test]
fn translated_and_rotated_coupled_sheets_keep_loads_in_the_world_frame() {
    let p = fixture("coupled-rotation");
    let export = || p.run(&["--assembly-case-deck", "pull", "case.inp"]).unwrap();
    let report = export();
    assert!(
        report.contains("shell occurrences 2\nconforming seams 1\n"),
        "{report}"
    );
    assert!(
        report.contains("moment about origin N mm (0.000000000000e0, -1.000000000000e2, -8.300000000000e3)"),
        "{report}"
    );
    let original = fs::read_to_string(p.0.join("assembly.fg")).unwrap();
    let rotated = original
        .replace("128mm, 64mm, 0))", "128mm, 64mm, 0), x: (0,1,0), z: (0,0,1))")
        .replace("144mm, 74mm, 0))", "118mm, 80mm, 0), x: (0,1,0), z: (0,0,1))");
    p.write("assembly.fg", &rotated);
    let study = fs::read_to_string(p.0.join("insert_study.fg")).unwrap();
    p.write("insert_study.fg", &study.replace("210000", "70000"));
    let report = export();
    assert!(
        report.contains("resultant N (1.000000000000e2, 0.000000000000e0, 0.000000000000e0)"),
        "{report}"
    );
    assert!(
        report.contains("moment about origin N mm (0.000000000000e0, -1.000000000000e2, -9.300000000000e3)"),
        "{report}"
    );
    let deck = fs::read_to_string(p.0.join("case.inp")).unwrap();
    assert!(deck.contains("*ELASTIC\n70000, 0.3") && deck.contains("*ELASTIC\n210000, 0.3"));
    let with_reference =
        format!("{rotated}\nguide = part(\"ring.fg\", reference: true, ground: true, at: (0,0,50))\n");
    p.write("assembly.fg", &with_reference);
    assert_eq!(export(), report);
    assert_eq!(fs::read_to_string(p.0.join("case.inp")).unwrap(), deck);
}

#[test]
fn bad_seam_or_attachment_preserves_the_last_complete_assembly_deck() {
    let p = fixture("coupled-refusals");
    let manifest = fs::read_to_string(p.0.join("study.fg")).unwrap();
    let scene = fs::read_to_string(p.0.join("assembly.fg")).unwrap();
    let export = || p.run(&["--assembly-case-deck", "pull", "case.inp"]);
    export().unwrap();
    let saved = fs::read(p.0.join("case.inp")).unwrap();
    for (from, to, diagnostic) in [
        ("plug:bore", "plug:@outer", "complete open rim"),
        ("frame:opening", "missing:opening", "missing"),
        ("frame:@outer", "frame:opening", "complete open rim"),
    ] {
        p.write("study.fg", &manifest.replace(from, to));
        let err = export().unwrap_err();
        assert!(err.to_lowercase().contains(diagnostic), "{err}");
        assert_eq!(fs::read(p.0.join("case.inp")).unwrap(), saved);
    }
    p.write("study.fg", &manifest);
    p.write(
        "assembly.fg",
        &scene.replace("144mm, 74mm, 0", "144mm, 74mm, 0.01mm"),
    );
    assert!(export().unwrap_err().contains("noncoincident"));
    p.write(
        "assembly.fg",
        &format!("{scene}\nspare = part(\"one_plate.fg\", ground: true)\n"),
    );
    assert!(export().unwrap_err().contains("unassigned physical occurrence"));
    assert_eq!(fs::read(p.0.join("case.inp")).unwrap(), saved);
    p.write("assembly.fg", &scene);
    fs::create_dir(p.0.join("conflict.inp")).unwrap();
    assert!(p.run(&["--assembly-case-deck", "pull", "conflict.inp"]).is_err());
    assert!(p.0.join("conflict.inp").is_dir());
    assert!(
        !fs::read_dir(&p.0)
            .unwrap()
            .any(|f| f.unwrap().file_name().to_string_lossy().ends_with(".tmp"))
    );
}

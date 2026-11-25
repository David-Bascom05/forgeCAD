use super::{Project, SHELL_PART, SHELL_STUDY};
use std::fs;

const MANIFEST: &str = r#"structural
assembly = "scene.fg"
shell_studies = {plate: "local/study.fg"}
"#;
const SCENE: &str = r#"assembly
kit = subassembly("local/kit.fg", ground: true)
spare = part("copy/shell_plate.fg", ground: true, at: (200,0,0))
guide = part("local/shell_plate.fg", reference: true, ground: true, at: (0,0,12))
skip = part("local/shell_plate.fg", suppressed: true)
"#;

fn fixture(name: &str) -> Project {
    let p = Project::new(name);
    for folder in ["local", "copy"] {
        fs::create_dir_all(p.0.join(folder)).unwrap();
        p.write(&format!("{folder}/shell_plate.fg"), SHELL_PART);
        p.write(&format!("{folder}/study.fg"), SHELL_STUDY);
    }
    p.write("local/kit.fg","assembly\na = part(\"shell_plate.fg\", ground: true)\nb = part(\"./shell_plate.fg\", ground: true, at: (80,0,0))\n");
    p.write("scene.fg", SCENE);
    p.write("study.fg", MANIFEST);
    p
}

fn count(report: &str, prefix: &str) -> usize {
    report
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("{prefix} absent from {report}"))
        .parse()
        .unwrap()
}

#[test]
fn assembly_meshes_bind_exact_nested_sources_and_follow_part_and_placement_revisions() {
    let p = fixture("assembly-mesh-nested");
    let inspect = || p.run(&["--assembly-mesh", "--list"]).unwrap();
    let baseline = inspect();
    assert!(
        baseline.contains("occurrence kit.b assigned plate source local/shell_plate.fg origin mm (80, 0, 0)"),
        "{baseline}"
    );
    assert!(
        baseline.contains("occurrence spare unassigned source copy/shell_plate.fg"),
        "{baseline}"
    );
    assert!(baseline.contains("occurrence guide reference source local/shell_plate.fg"));
    assert!(baseline.contains("occurrence skip suppressed declaration local/shell_plate.fg"));
    assert_eq!(count(&baseline, "assigned occurrences "), 2);
    for prefix in [
        "meshed definitions ",
        "unassigned occurrences ",
        "reference occurrences ",
        "suppressed occurrences ",
    ] {
        assert_eq!(count(&baseline, prefix), 1);
    }
    let nodes = count(&baseline, "instanced nodes ");
    let elements = count(&baseline, "instanced S3 elements ");
    assert!(baseline.contains(&format!(
        "assigned plate occurrences 2 nodes {} S3 elements {} source local/shell_plate.fg",
        nodes / 2,
        elements / 2
    )));
    p.write(
        "copy/shell_plate.fg",
        &SHELL_PART.replace("width = 60", "width = 70"),
    );
    assert_eq!(baseline, inspect());
    p.write(
        "scene.fg",
        &SCENE.replace("copy/shell_plate.fg", "local/shell_plate.fg"),
    );
    let added = inspect();
    assert_eq!(count(&added, "instanced S3 elements "), 3 * elements / 2);
    assert_eq!(count(&added, "unassigned occurrences "), 0);
    p.write(
        "local/shell_plate.fg",
        &SHELL_PART.replace("width = 60", "width = 96"),
    );
    let revised = inspect();
    assert!(count(&revised, "instanced nodes ") > 3 * nodes / 2);
    assert_eq!(count(&revised, "assigned occurrences "), 3);
}

#[test]
fn duplicate_stale_variant_and_wrong_body_assignments_are_diagnosed() {
    let p = fixture("assembly-mesh-refusals");
    let error = || p.run(&["--assembly-mesh"]).unwrap_err();
    p.write(
        "study.fg",
        &MANIFEST.replace(
            "plate: \"local/study.fg\"",
            "one: \"local/study.fg\", two: \"local/study.fg\"",
        ),
    );
    assert!(error().contains("multiple shell studies target the same part"));
    p.write("study.fg", &MANIFEST.replace("local/study.fg", "copy/study.fg"));
    p.write(
        "scene.fg",
        &SCENE.replace("copy/shell_plate.fg", "local/shell_plate.fg"),
    );
    assert!(error().contains("no live physical occurrence"));
    p.write("study.fg", MANIFEST);
    p.write(
        "scene.fg",
        "assembly\nv = part(\"local/shell_plate.fg\", with: {width: 84}, ground: true)\n",
    );
    let message = error();
    assert!(
        message.contains("uses variant") && message.contains("default source"),
        "{message}"
    );
    p.write(
        "local/shell_plate.fg",
        &format!("{}\nflat = unfold(plate)\n", SHELL_PART),
    );
    p.write(
        "scene.fg",
        "assembly\nf = part(\"local/shell_plate.fg\", body: \"flat\", ground: true)\n",
    );
    let message = error();
    assert!(
        message.contains("placed body") || message.contains("assembly body"),
        "{message}"
    );
}

#[test]
fn nested_placement_revision_transforms_mesh_frames_and_preserves_membership() {
    let p = fixture("assembly-mesh-frames");
    let scene = r#"assembly
kit = subassembly("local/kit.fg", ground: true, at: pose(at: (5,10,99), x: (0,1,0), z: (0,0,1)))
guide = subassembly("local/kit.fg", reference: true, ground: true, at: (0,0,120))
skip = subassembly("local/kit.fg", suppressed: true)
"#;
    p.write("scene.fg", scene);
    let inspect = || p.run(&["--assembly-mesh", "--list"]).unwrap();
    let initial = inspect();
    assert_eq!(count(&initial, "assigned occurrences "), 2);
    assert_eq!(count(&initial, "reference occurrences "), 2);
    assert_eq!(count(&initial, "suppressed occurrences "), 2);
    for (child, declaration) in [("a", "shell_plate.fg"), ("b", "./shell_plate.fg")] {
        assert!(initial.contains(&format!(
            "occurrence guide.{child} reference source local/shell_plate.fg"
        )));
        assert!(initial.contains(&format!(
            "occurrence skip.{child} suppressed declaration {declaration}"
        )));
    }
    // The kit rotates its local +X into world +Y; child b is 80 mm along local X.
    assert!(
        initial.contains(
            "kit.b assigned plate source local/shell_plate.fg origin mm (5, 90, 99) x (0, 1, 0) z (0, 0, 1)"
        ),
        "{initial}"
    );
    p.write(
        "scene.fg",
        &scene.replace("(5,10,99), x: (0,1,0)", "(14,30,42), x: (0,-1,0)"),
    );
    let revised = inspect();
    assert!(revised.contains("kit.b assigned plate source local/shell_plate.fg origin mm (14, -50, 42) x (0, -1, 0) z (0, 0, 1)"),"{revised}");
    assert_eq!(
        initial.split_once("\noccurrence ").unwrap().0,
        revised.split_once("\noccurrence ").unwrap().0
    );
}

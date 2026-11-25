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

#[test]
fn assembly_seams_and_model_includes_require_complete_cad_face_groups() {
    let p = Project::new("coupled-mixed-cut");
    // Both the flange's underside and the pin hole have radius 4 mm. Only the bore
    // is a complete physical rim on the midsurface; retaining it alone loses a face.
    p.write(
        "frame.fg",
        r#"sketch plan(on: xy) { outline = rect(corner: (0,0), size: (40,30)) }
base = sheet(plan, t: 2, r: 2, bend: kfactor(ratio(0.4)))
fl = flange(base.edge(plan.outline[1]), height: 20, side: "up")
sketch drilled(on: base.top) { opening = circle((10,10),4) }
bore = cutout(drilled, wall: base)
grouped = {faces: faces(shape: "cyl", r: 4)}
"#,
    );
    p.write(
        "plug.fg",
        r#"sketch plan(on: xy) { outline = circle((10,10),4) }
base = sheet(plan, t: 2, r: 2, bend: kfactor(ratio(0.4)))
sketch drilled(on: base.top) { opening = circle((10,10),1) }
bore = cutout(drilled, wall: base)
"#,
    );
    let plug = r#"structural
part = "plug.fg"
sheet = "base"
size_mm = 3
max_chord_mm = 0.001
hole_feature = "bore"
young_mpa = 200000
poisson = 0.3
"#;
    p.write("plug_study.fg", plug);
    let frame = format!("{}bend_feature = \"fl\"\n", plug.replace("plug.fg", "frame.fg"));
    p.write("frame_study.fg", &frame);
    p.write(
        "scene.fg",
        "assembly\nframe = part(\"frame.fg\",ground:true)\nplug = part(\"plug.fg\",ground:true)\n",
    );
    let manifest = r#"structural
assembly = "scene.fg"
shell_studies = {frame: "frame_study.fg", insert: "plug_study.fg"}
seams = [("frame:bore","plug:@outer")]
static_cases = {pull: {fixed_translations: ["frame:@outer"], rim_forces: [{on: "plug:bore", total_n: (100,0,0)}]}}
"#;
    p.write("study.fg", manifest);
    let export = || p.run(&["--assembly-case-deck", "pull", "solved.inp"]);
    assert!(export().unwrap().contains("conforming seams 1"));
    let good = fs::read(p.0.join("solved.inp")).unwrap();
    p.write("frame_study.fg", &frame.replace("\"bore\"", "\"grouped\""));
    p.write("study.fg", &manifest.replace("frame:bore", "frame:grouped"));
    let err = export().unwrap_err();
    assert!(
        err.contains("grouped does not map completely to inner contours"),
        "{err}"
    );
    assert_eq!(good, fs::read(p.0.join("solved.inp")).unwrap());

    // A downstream deck can also reference a named set in a model-only include.
    p.write("study.fg", &frame);
    let include = || p.run(&["--shell-deck", "frame.inp"]);
    include().unwrap();
    let good = fs::read(p.0.join("frame.inp")).unwrap();
    p.write("study.fg", &frame.replace("\"bore\"", "\"grouped\""));
    assert!(
        p.run(&["--inspect"])
            .unwrap_err()
            .contains("grouped does not map completely to inner contours")
    );
    let err = include().unwrap_err();
    assert!(
        err.contains("grouped does not map completely to inner contours"),
        "{err}"
    );
    assert_eq!(good, fs::read(p.0.join("frame.inp")).unwrap());
}

#[test]
fn coupled_assembly_charges_expansion_before_retaining_further_definitions() {
    let p = Project::new("coupled-retention-budget");
    let recipe = SHELL_STUDY
        .replace("size_mm = 6", "size_mm = 1")
        .replace("min_quality = 0.18", "min_quality = 0.0");
    for name in ["a", "z"] {
        p.write(&format!("{name}.fg"), SHELL_PART);
        p.write(
            &format!("{name}_study.fg"),
            &recipe.replace("shell_plate.fg", &format!("{name}.fg")),
        );
    }
    p.write(
        "scene.fg",
        r#"assembly
for i in 0..180 {
    large = part("a.fg",ground:true)
}
last = part("z.fg",ground:true)
"#,
    );
    let manifest = "structural\nassembly = \"scene.fg\"\nshell_studies = {large: \"a_study.fg\", last: \"z_study.fg\"}\n";
    p.write("study.fg", manifest);
    let audit = p.run(&["--assembly-mesh"]).unwrap();
    assert!(
        count(&audit, "instanced nodes ") > 600_000 && count(&audit, "instanced S3 elements ") > 1_000_000
    );
    // This recipe would fail if the exporter built the second definition.
    p.write(
        "z_study.fg",
        &recipe
            .replace("shell_plate.fg", "z.fg")
            .replace("min_quality = 0.0", "min_quality = 1"),
    );
    p.write("study.fg",&format!("{manifest}seams = [(\"large[0]:clearance\",\"last:@outer\")]\nstatic_cases = {{pull: {{fixed_translations: [\"last:clearance\"], rim_forces: [{{on: \"large[0]:@outer\", total_n: (100,0,0)}}]}}}}\n"));
    let err = p
        .run(&["--assembly-case-deck", "pull", "oversize.inp"])
        .unwrap_err();
    assert!(
        err.contains("budget is 600000 nodes and 1000000 elements"),
        "{err}"
    );
    assert!(!p.0.join("oversize.inp").exists());
}

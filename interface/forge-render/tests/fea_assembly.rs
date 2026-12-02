//! Published native assembly views agree with a fresh preparation at desktop entry points.
use forge_fea_lang::{AssemblyCache, AssemblyPreview};
use forge_render::gui::Headless;
use std::{collections::BTreeSet, fs, path::Path};

fn fresh(path: &Path) -> AssemblyPreview {
    AssemblyCache::default()
        .update(path, &fs::read_to_string(path).unwrap())
        .unwrap()
}

fn wait_published(h: &mut Headless, expected: &str) {
    assert!(
        h.until(
            |g| g.shell.place("fea:sample").is_some() && g.fea_mesh_signature().as_deref() == Some(expected)
        ),
        "assembly did not publish the expected geometry: {}",
        h.gui.shell.status
    );
}

#[test]
fn rack_opens_as_four_instanced_hinge_meshes() {
    let Ok(mut h) = Headless::new((1280., 800.), 1.) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
    let rack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural/rack_assembly_mesh.fg");
    let snapshot = fresh(&rack);
    assert_eq!(snapshot.definitions.len(), 1);
    assert_eq!(
        (
            snapshot.occurrences.len(),
            snapshot.unassigned,
            snapshot.reference
        ),
        (4, 849, 7)
    );
    let mesh = &snapshot.definitions[0].preview.mesh;
    assert_eq!((mesh.points.len(), mesh.triangles.len()), (659, 1043));
    let names: BTreeSet<_> = snapshot.occurrences.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        BTreeSet::from(["f_brk_b", "f_brk_t", "r_brk_b", "r_brk_t"])
    );
    // Solved placements put the same local hinge vertex at opposite ends and heights of the rack.
    let first = mesh.points[0];
    let vertex = |name: &str| {
        let o = snapshot.occurrences.iter().find(|o| o.name == name).unwrap();
        assert_eq!(o.definition, 0);
        o.pose.point_to_world(first)
    };
    assert!(vertex("f_brk_t").z - vertex("f_brk_b").z > 800.);
    assert!(vertex("r_brk_b").y - vertex("f_brk_b").y > 700.);
    h.gui.open(rack.to_str().unwrap());
    wait_published(&mut h, &snapshot.signature());
    assert!(
        h.gui
            .shell
            .status
            .contains("4 assigned · 849 unassigned · 7 reference")
    );
    assert!(h.click("fea:sample"));
    h.step();
}

#[test]
fn open_assembly_rebuilds_when_its_nested_document_changes_on_disk() {
    let Ok(mut h) = Headless::new((1280., 800.), 1.) else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    // every click's frame runs twice, the second pass with no input
    h.discard_on_release();
    let dir = std::env::temp_dir().join(format!("forge-render-fea-revision-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = root.join("../forge-fea-lang/tests/fixtures/assembly_revision");
    let structural = root.join("../../examples/structural");
    for name in ["analysis.fg", "kit.fg", "scene.fg"] {
        fs::copy(fixture.join(name), dir.join(name)).unwrap();
    }
    let recipe = fs::read_to_string(structural.join("shell_plate_study.fg")).unwrap();
    for label in ["front", "back"] {
        let name = format!("{label}.fg");
        fs::copy(structural.join("shell_plate.fg"), dir.join(&name)).unwrap();
        fs::write(
            dir.join(format!("{label}_study.fg")),
            recipe.replace("shell_plate.fg", &name),
        )
        .unwrap();
    }
    let manifest = dir.join("analysis.fg");
    let original = fresh(&manifest).signature();
    h.gui.open(manifest.to_str().unwrap());
    wait_published(&mut h, &original);
    h.gui.check_files();
    let nested = dir.join("kit.fg");
    let source = fs::read_to_string(&nested).unwrap();
    fs::write(&nested, source.replace("(85,0,10)", "(91,0,10)")).unwrap();
    h.gui.check_files();
    let revised = fresh(&manifest).signature();
    assert_ne!(original, revised);
    wait_published(&mut h, &revised);
    fs::remove_dir_all(dir).unwrap();
}

use forge_fea_lang::assembly::solid_scene;
use forge_math::Point3;
use std::{fs, path::Path};

#[test]
fn repeated_solid_definitions_stay_local_under_rotation_and_track_unsaved_manifest_and_cad() {
    let source = include_str!("../../../examples/structural/solid_assembly/analysis.fg")
        .replace("../../machined/bracket_fea.fg", "bracket_fea.fg");
    let scene = include_str!("../../../examples/structural/solid_assembly/brackets.fg")
        .replace("../../machined/bracket.fg", "bracket.fg");
    let bracket = include_str!("../../../examples/machined/bracket.fg");
    let study = include_str!("../../../examples/machined/bracket_fea.fg");
    let root = forge_dirs::temp_dir().join(format!("tet10-solid-scene-{}", forge_dirs::process_id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("bracket.fg"), bracket).unwrap();
    fs::write(root.join("bracket_fea.fg"), study).unwrap();
    fs::write(root.join("brackets.fg"), &scene).unwrap();
    let path = root.join("unsaved.fg");
    let fresh = solid_scene(&path, &source).unwrap();
    assert_eq!(fresh.definitions.len(), 1);
    assert_eq!(fresh.occurrences.len(), 2);
    assert_eq!((fresh.unassigned, fresh.reference, fresh.suppressed), (0, 0, 0));
    assert!(fresh.dependencies.current());
    assert!(fresh.assembly.ends_with(Path::new("brackets.fg")));
    let published = fresh.signature();
    let disk = root.join("persisted.fg");
    fs::write(&disk, &source).unwrap();
    assert_eq!(
        published,
        forge_fea_lang::assembly::solid_signature(&disk).unwrap()
    );
    let local = &fresh.definitions[0].preview.domain.mesh;
    assert_eq!(local.points.len(), 2115);
    assert_eq!(local.cells.len(), 1146);
    let right = fresh.occurrences.iter().find(|o| o.name == "right").unwrap();
    assert_eq!(right.definition, 0);
    let id = local
        .points
        .iter()
        .position(|p| p.x == 20. && p.y == 0. && p.z == 0.)
        .unwrap();
    let p = local.points[id];
    assert_eq!(
        right.pose.point_to_world(Point3::new(p.x, p.y, p.z)),
        Point3::new(120., 30., 30.)
    );
    fs::write(
        root.join("bracket.fg"),
        bracket.replace("shared t = 14", "shared t = 16"),
    )
    .unwrap();
    assert!(!fresh.dependencies.current());
    assert_eq!(fresh.signature(), published);
    let revised = solid_scene(&path, &source).unwrap();
    assert_ne!(
        revised.definitions[0].preview.signature(),
        fresh.definitions[0].preview.signature()
    );
    assert_ne!(revised.signature(), published);
    assert!(revised.dependencies.current());
    assert!(!path.exists());
    let mixed = format!("{source}\nshell_studies = {{other: \"no.fg\"}}");
    assert!(
        solid_scene(&path, &mixed)
            .unwrap_err()
            .contains("--assembly-mesh")
    );
    fs::remove_dir_all(root).unwrap();
}

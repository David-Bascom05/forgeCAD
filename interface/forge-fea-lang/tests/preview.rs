use forge_fea_lang::{preview, source_part};
use std::{collections::BTreeSet, fs, path::Path};

const CHANNEL: &str = include_str!("../../../examples/structural/slotted_channel_study.fg");

#[test]
fn folded_preview_exposes_actual_walls_bands_rims_and_gate_quality() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural");
    let path = dir.join("unsaved-preview.fg");
    let out = preview(&path, CHANNEL).unwrap();
    assert_eq!(source_part(&path, CHANNEL).unwrap(), out.part);
    assert_eq!(out.part, dir.join("slotted_channel.fg"));
    assert_eq!(out.sheet, "base");
    assert_eq!(out.hole_feature.as_deref(), Some("mount_cut"));
    assert_eq!((out.size_mm, out.hole_size_mm), (3., 0.6));
    assert_eq!(out.mesh.triangles.len(), 1075);
    assert_eq!(out.mesh.points.len(), 627);
    assert!(
        out.mesh
            .sets
            .iter()
            .any(|(s, ids)| s == "CUT_service_cut" && !ids.is_empty())
    );
    assert_eq!(out.qualities.len(), out.mesh.triangles.len());
    let mut next = 0;
    let mut owners = BTreeSet::new();
    for patch in &out.patches {
        assert_eq!(patch.elements.start, next);
        assert!(!patch.elements.is_empty());
        next = patch.elements.end;
        owners.insert((patch.feature.as_str(), patch.bend));
    }
    assert_eq!(next, out.mesh.triangles.len());
    assert_eq!(
        owners,
        BTreeSet::from([
            ("base", false),
            ("raised", false),
            ("returned", false),
            ("raised", true),
            ("returned", true)
        ])
    );
    for (&tri, &quality) in out.mesh.triangles.iter().zip(&out.qualities) {
        let [a, b, c] = tri.map(|i| out.mesh.points[i as usize]);
        let expected = 2. * 3_f64.sqrt() * (b - a).cross(c - a).length()
            / ((b - a).length_sq() + (c - b).length_sq() + (a - c).length_sq());
        assert_eq!(quality, expected);
    }
    assert_eq!(out.qualities[out.worst_element - 1], out.minimum_quality);
    assert!(out.report.contains(&format!(
        "minimum triangle quality {:.6} at element {}",
        out.minimum_quality, out.worst_element
    )));
    assert!(out.dependencies.current() && out.dependencies.0.contains_key(&out.part));
}

#[test]
fn flat_preview_uses_unsaved_recipe_and_tracks_missing_or_changed_source() {
    let dir = forge_dirs::temp_dir().join(format!("forge-shell-preview-deps-{}", forge_dirs::process_id()));
    fs::create_dir_all(&dir).unwrap();
    let recipe = include_str!("../../../examples/structural/shell_plate_study.fg")
        .replace("hole_size_mm = 1", "hole_size_mm = 0.5");
    let path = dir.join("never-written.fg");
    let cad = dir.join("shell_plate.fg");
    let watch = forge_lang::deps::watch();
    assert!(preview(&path, &recipe).is_err());
    assert!(watch.done().0.contains_key(&cad));
    let materials = dir.join("materials");
    fs::create_dir_all(&materials).unwrap();
    let library = materials.join("project.toml");
    let metal = "[[material]]\nname = \"Preview alloy\"\nfamily = \"steel\"\ndensity = 7850\nyoungs = 200\ncolour = \"#808080\"\nsource = \"fixture\"\n";
    fs::write(&library, metal).unwrap();
    let source = format!(
        "properties(material: \"Preview alloy\")\n{}",
        include_str!("../../../examples/structural/shell_plate.fg")
    );
    fs::write(&cad, &source).unwrap();
    let out = preview(&path, &recipe).unwrap();
    assert_eq!(out.hole_size_mm, 0.5);
    assert!(out.dependencies.current());
    assert_eq!(out.patches.len(), 1);
    assert_eq!(out.patches[0].feature, "plate");
    assert_eq!(out.patches[0].elements, 0..out.mesh.triangles.len());
    assert!(out.qualities.len() == out.mesh.triangles.len() && !out.patches[0].bend);
    fs::write(&cad, source.replace("width = 60", "width = 68")).unwrap();
    assert!(!out.dependencies.current());
    let revised = preview(&path, &recipe).unwrap();
    assert!(revised.dependencies.current() && revised.mesh.points != out.mesh.points);
    assert!(revised.dependencies.0.contains_key(&library));
    fs::write(&library, metal.replace("7850", "7750")).unwrap();
    assert!(!revised.dependencies.current());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn quality_only_failures_remain_locatable_and_do_not_authorize_export() {
    use forge_fea_lang::shell::export;
    let dir = forge_dirs::temp_dir().join(format!(
        "forge-shell-preview-quality-{}",
        forge_dirs::process_id()
    ));
    fs::create_dir_all(&dir).unwrap();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/structural");
    for (study, part) in [
        ("shell_plate_study.fg", "shell_plate.fg"),
        ("slotted_channel_study.fg", "slotted_channel.fg"),
    ] {
        fs::copy(examples.join(part), dir.join(part)).unwrap();
        let base = fs::read_to_string(examples.join(study)).unwrap();
        let path = dir.join(study);
        let baseline = preview(&path, &base).unwrap();
        assert!(baseline.quality_issue.is_none());
        let mut strict = base
            .lines()
            .filter(|s| !s.starts_with("min_quality"))
            .collect::<Vec<_>>()
            .join("\n");
        strict.push_str("\nmin_quality = 1\n");
        let failed = preview(&path, &strict).unwrap();
        assert!(
            failed
                .quality_issue
                .unwrap()
                .contains(&format!("element {}", baseline.worst_element))
        );
        assert_eq!(failed.mesh.points, baseline.mesh.points);
        assert_eq!(failed.mesh.triangles, baseline.mesh.triangles);
        assert_eq!(failed.qualities, baseline.qualities);
        fs::write(&path, &strict).unwrap();
        let deck = dir.join("saved.inp");
        fs::write(&deck, "previous successful deck").unwrap();
        assert!(
            export(&path, &deck, None)
                .unwrap_err()
                .contains("failed acceptance")
        );
        assert_eq!(fs::read_to_string(deck).unwrap(), "previous successful deck");
        let area_rejected = strict.replace("max_relative_area_error = 0.001", "max_relative_area_error = 0");
        assert!(
            preview(&path, &area_rejected)
                .unwrap_err()
                .contains("failed acceptance")
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn symlinked_part_source_remains_current_until_its_bytes_or_target_change() {
    use std::os::unix::fs::symlink;
    let dir = forge_dirs::temp_dir().join(format!("forge-shell-preview-link-{}", forge_dirs::process_id()));
    fs::create_dir_all(&dir).unwrap();
    let recipe = include_str!("../../../examples/structural/shell_plate_study.fg");
    let cad = include_str!("../../../examples/structural/shell_plate.fg");
    let link = dir.join("shell_plate.fg");
    symlink("a.fg", &link).unwrap();
    let path = dir.join("study.fg");
    let watch = forge_lang::deps::watch();
    assert!(preview(&path, recipe).is_err());
    let missing = watch.done();
    assert!(missing.current());
    fs::write(dir.join("a.fg"), cad).unwrap();
    assert!(!missing.current());
    let first = preview(&path, recipe).unwrap();
    assert!(first.dependencies.current());
    // A new target can select different relative CAD inputs even when its bytes match.
    fs::write(dir.join("same.fg"), cad).unwrap();
    symlink("same.fg", dir.join("next")).unwrap();
    fs::rename(dir.join("next"), &link).unwrap();
    assert!(!first.dependencies.current());
    let same = preview(&path, recipe).unwrap();
    assert!(same.dependencies.current());
    // Same-length replacement; timestamps are not the identity.
    fs::write(dir.join("b.fg"), cad.replace("width = 60", "width = 64")).unwrap();
    symlink("b.fg", dir.join("next")).unwrap();
    fs::rename(dir.join("next"), &link).unwrap();
    assert!(!same.dependencies.current());
    let revised = preview(&path, recipe).unwrap();
    assert!(revised.dependencies.current());
    assert_ne!(revised.mesh.points, first.mesh.points);
    fs::write(dir.join("b.fg"), cad).unwrap();
    assert!(!revised.dependencies.current());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn primary_source_validation_streams_past_the_general_dependency_limit() {
    use forge_lang::deps;
    use std::io::{Seek, SeekFrom, Write};
    let path = forge_dirs::temp_dir().join(format!(
        "forge-shell-source-large-{}.fg",
        forge_dirs::process_id()
    ));
    let mut file = fs::File::create(&path).unwrap();
    file.set_len(deps::LIMIT + 1).unwrap();
    let watch = deps::watch();
    let bytes = deps::read_source(&path).unwrap();
    assert_eq!(bytes.len() as u64, deps::LIMIT + 1);
    drop(bytes);
    let captured = watch.done();
    let mut stored = forge_lang::store::Out::default();
    captured.write(&mut stored);
    let restored = deps::Deps::read(&mut forge_lang::store::In(&stored.0)).unwrap();
    assert_eq!(captured, restored);
    assert!(restored.current());
    file.seek(SeekFrom::End(-1)).unwrap();
    file.write_all(b"x").unwrap();
    assert!(!captured.current());
    fs::remove_file(path).unwrap();
}

#[test]
fn browser_source_reads_share_an_immutable_snapshot() {
    use forge_dirs::fs::mem;
    use std::sync::Arc;
    let path = "/fea-preview-source-snapshot/part.fg";
    mem::write(path, b"before").unwrap();
    let first = mem::read_shared(path).unwrap();
    assert!(Arc::ptr_eq(&first, &mem::read_shared(path).unwrap()));
    mem::write(path, b"after").unwrap();
    assert_eq!(first.as_slice(), b"before");
    assert_eq!(mem::read_shared(path).unwrap().as_slice(), b"after");
    mem::unload("/fea-preview-source-snapshot");
}

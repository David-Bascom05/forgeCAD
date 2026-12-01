#![cfg(unix)]
use forge_fea_lang::AssemblyCache;
use forge_lang::deps;
use std::{fs, os::unix::fs::symlink};

#[test]
fn an_unassigned_recipe_can_recover_when_its_part_alias_changes() {
    let dir = forge_dirs::temp_dir().join(format!("forge-fea-recipe-alias-{}", forge_dirs::process_id()));
    fs::create_dir(&dir).unwrap();
    let plate = include_str!("../../../examples/structural/shell_plate.fg");
    // The copy has identical geometry, but is a separate, unplaced source.
    for name in ["placed.fg", "copy.fg"] {
        fs::write(dir.join(name), plate).unwrap();
    }
    fs::write(
        dir.join("recipe.fg"),
        include_str!("../../../examples/structural/shell_plate_study.fg")
            .replace("shell_plate.fg", "alias.fg"),
    )
    .unwrap();
    fs::write(
        dir.join("scene.fg"),
        "assembly\na = part(\"placed.fg\", ground: true)\n",
    )
    .unwrap();
    let manifest = "structural\nassembly = \"scene.fg\"\nshell_studies = {plate: \"recipe.fg\"}\n";
    let mut cache = AssemblyCache::default();
    let alias = dir.join("alias.fg");
    symlink("missing.fg", &alias).unwrap();

    let captured = deps::watch();
    assert!(cache.update(&dir.join("analysis.fg"), manifest).is_err());
    let missing = captured.done();
    assert!(missing.current());
    fs::rename(dir.join("copy.fg"), dir.join("missing.fg")).unwrap();
    assert!(!missing.current());

    let captured = deps::watch();
    let refusal = cache.update(&dir.join("analysis.fg"), manifest).unwrap_err();
    assert!(refusal.contains("no live physical occurrence"), "{refusal}");
    let wrong = captured.done();
    assert!(wrong.current());
    fs::remove_file(&alias).unwrap();
    symlink("placed.fg", &alias).unwrap();
    assert!(!wrong.current());
    let scene = cache.update(&dir.join("analysis.fg"), manifest).unwrap();
    assert_eq!(scene.occurrences[0].name, "a");
    assert_eq!((scene.remeshed, scene.reused), (1, 0));
    fs::remove_dir_all(dir).unwrap();
}

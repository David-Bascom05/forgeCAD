use forge_fea_lang::{AssemblyCache, AssemblyPreview};
use forge_lang::deps::{self, Deps};
use std::{fs, path::PathBuf, sync::Arc};

const PLATE: &str = include_str!("../../../examples/structural/shell_plate.fg");
const STUDY: &str = include_str!("../../../examples/structural/shell_plate_study.fg");
const IMPORT: &str = include_str!("../../../examples/structural/imported_plate/imported.fg");
const STEP: &str = include_str!("../../../examples/structural/imported_plate/plate.step");

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Self {
        let dir =
            forge_dirs::temp_dir().join(format!("forge-held-inputs-{tag}-{}", forge_dirs::process_id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn put(&self, name: &str, data: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn observe(&self, cache: &mut AssemblyCache, source: &str) -> (Result<AssemblyPreview, String>, Deps) {
        let watch = deps::watch();
        let result = cache
            .update_current(&self.0.join("analysis.fg"), source)
            .map(|preview| preview.expect("the fixture's inputs are stable during each call"));
        let seen = watch.done();
        assert!(seen.current());
        if let Ok(snapshot) = &result {
            assert_eq!(snapshot.dependencies, seen);
        }
        (result, seen)
    }

    fn compare(&self, cache: &mut AssemblyCache, source: &str) -> AssemblyPreview {
        let (actual, observed) = self.observe(cache, source);
        let actual = actual.unwrap();
        let (cold, fresh) = self.observe(&mut AssemblyCache::default(), source);
        let cold = cold.unwrap();
        assert_eq!(actual.signature(), cold.signature());
        assert_eq!(observed, fresh);
        assert_eq!(actual.assembly, cold.assembly);
        for (a, b) in actual.definitions.iter().zip(&cold.definitions) {
            assert_eq!(a.label, b.label);
            assert_eq!(a.study, b.study);
            assert_eq!(a.preview.part, b.preview.part);
            assert_eq!(a.preview.report, b.preview.report);
        }
        actual
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest(scene: &str, recipe: &str) -> String {
    format!("structural\nassembly = \"{scene}\"\nshell_studies = {{panel: \"{recipe}\"}}\n")
}

#[test]
fn moved_identical_recipe_rebinds_relative_parts_and_preserves_clone_snapshots() {
    let p = Project::new("rename");
    let recipe = STUDY.replace("shell_plate.fg", "plate.fg");
    p.put(
        "scene.fg",
        "assembly\na = part(\"placed/plate.fg\", ground: true)\n",
    );
    for folder in ["placed", "other"] {
        p.put(&format!("{folder}/plate.fg"), PLATE);
    }
    p.put("placed/recipe.fg", &recipe);
    let initial = manifest("scene.fg", "placed/recipe.fg");
    let moved = manifest("scene.fg", "other/recipe.fg");
    let mut original = AssemblyCache::default();
    let first = p.compare(&mut original, &initial);
    let prior_bits = first.signature();
    let mut worker = original.clone();

    fs::rename(p.0.join("placed/recipe.fg"), p.0.join("other/recipe.fg")).unwrap();
    assert!(!first.dependencies.current());
    let (refused, observation) = p.observe(&mut worker, &moved);
    let (fresh, _) = p.observe(&mut AssemblyCache::default(), &moved);
    let refused = refused.unwrap_err();
    assert!(refused.contains("no live physical occurrence"), "{refused}");
    assert_eq!(refused, fresh.unwrap_err());
    p.put(
        "other/recipe.fg",
        &recipe.replace("\"plate.fg\"", "\"../placed/plate.fg\""),
    );
    assert!(!observation.current());
    let repaired = p.compare(&mut worker, &moved);
    assert_eq!(first.signature(), prior_bits);
    assert_eq!(repaired.signature(), prior_bits);
    assert_ne!(repaired.definitions[0].study, first.definitions[0].study);
    assert!(!Arc::ptr_eq(
        &first.definitions[0].preview,
        &repaired.definitions[0].preview
    ));

    // The independent worker's failed and successful submissions never replace the original cache's state.
    p.put("placed/recipe.fg", &recipe);
    let resumed = p.compare(&mut original, &initial);
    assert!(Arc::ptr_eq(
        &first.definitions[0].preview,
        &resumed.definitions[0].preview
    ));
    assert!(Arc::ptr_eq(&first.occurrences, &resumed.occurrences));
    assert!(!Arc::ptr_eq(&repaired.occurrences, &resumed.occurrences));
}

#[test]
fn unassigned_import_is_observed_on_recipe_only_updates_and_failure_recovery() {
    let p = Project::new("unassigned");
    let recipe = STUDY.replace("shell_plate.fg", "plate.fg");
    p.put("plate.fg", PLATE);
    p.put("recipe.fg", &recipe);
    p.put("stock.fg", IMPORT);
    p.put("plate.step", STEP);
    p.put(
        "scene.fg",
        concat!(
            "assembly\npanel = part(\"plate.fg\", ground: true)\n",
            "auxiliary = part(\"stock.fg\", ground: true, at: (85,0,0))\n",
        ),
    );
    let manifest = manifest("scene.fg", "recipe.fg");
    let mut cache = AssemblyCache::default();
    let first = p.compare(&mut cache, &manifest);
    let revised_recipe = recipe.replace("210000", "180000");
    p.put("recipe.fg", &revised_recipe);
    let warm = p.compare(&mut cache, &manifest);
    assert_eq!(warm.unassigned, 1);
    assert!(Arc::ptr_eq(&first.occurrences, &warm.occurrences));
    let asset = p.0.join("plate.step");
    let asset = fs::canonicalize(asset).unwrap();
    assert!(warm.dependencies.paths().any(|file| file == asset));
    assert!(
        !warm.definitions[0]
            .preview
            .dependencies
            .paths()
            .any(|file| file == asset)
    );

    fs::remove_file(&asset).unwrap();
    assert!(!warm.dependencies.current());
    let (error, failed_inputs) = p.observe(&mut cache, &manifest);
    let (fresh, _) = p.observe(&mut AssemblyCache::default(), &manifest);
    assert_eq!(error.unwrap_err(), fresh.unwrap_err());
    fs::write(&asset, STEP).unwrap();
    assert!(!failed_inputs.current());
    let repaired = p.compare(&mut cache, &manifest);
    assert_eq!(warm.signature(), repaired.signature());
}

#[cfg(unix)]
#[test]
fn symlinked_directory_with_equal_scene_and_recipe_bytes_revalidates_child_bindings() {
    use std::os::unix::fs::symlink;
    let p = Project::new("dir-alias");
    let scene = "assembly\na = part(\"plate.fg\", ground: true)\n";
    let recipe = STUDY.replace("shell_plate.fg", "plate.fg");
    for (folder, width) in [("a", "60"), ("b", "64")] {
        p.put(&format!("{folder}/scene.fg"), scene);
        p.put(&format!("{folder}/recipe.fg"), &recipe);
        p.put(
            &format!("{folder}/plate.fg"),
            &PLATE.replace("width = 60", &format!("width = {width}")),
        );
    }
    let alias = p.0.join("live");
    symlink("a", &alias).unwrap();
    let source = manifest("live/scene.fg", "live/recipe.fg");
    let mut cache = AssemblyCache::default();
    let first = p.compare(&mut cache, &source);
    let warm = p.compare(&mut cache, &source);
    assert!(Arc::ptr_eq(&first.occurrences, &warm.occurrences));
    let next = p.0.join("next");
    symlink("b", &next).unwrap();
    fs::rename(next, alias).unwrap();
    assert!(!warm.dependencies.current());
    let rebound = p.compare(&mut cache, &source);
    assert_ne!(first.signature(), rebound.signature());
    assert_ne!(first.assembly, rebound.assembly);
    assert!(!Arc::ptr_eq(&first.occurrences, &rebound.occurrences));
}

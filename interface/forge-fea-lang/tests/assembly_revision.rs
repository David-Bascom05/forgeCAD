use forge_fea_lang::{AssemblyCache, AssemblyPreview, Preview};
use forge_math::Point3;
use std::{fs, path::PathBuf, sync::Arc};

const SCENE: &str = include_str!("fixtures/assembly_revision/scene.fg");
const KIT: &str = include_str!("fixtures/assembly_revision/kit.fg");
const MANIFEST: &str = include_str!("fixtures/assembly_revision/analysis.fg");
const PLATE: &str = include_str!("../../../examples/structural/shell_plate.fg");
const STUDY: &str = include_str!("../../../examples/structural/shell_plate_study.fg");

struct Project(PathBuf);

impl Project {
    fn put(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    fn update(&self, cache: &mut AssemblyCache) -> Result<AssemblyPreview, String> {
        cache.update(&self.0.join("analysis.fg"), MANIFEST)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn definition<'a>(s: &'a AssemblyPreview, label: &str) -> &'a Arc<Preview> {
    &s.definitions.iter().find(|d| d.label == label).unwrap().preview
}

// The circle discretization includes its +X extreme, even with an odd segment count.
fn rim_tip(s: &AssemblyPreview, name: &str) -> Point3 {
    let occ = s.occurrences.iter().find(|o| o.name == name).unwrap();
    let mesh = &s.definitions[occ.definition].preview.mesh;
    let ids = &mesh.sets.iter().find(|(k, _)| k == "CUT_clearance").unwrap().1;
    let tip = ids.iter().map(|&id| mesh.points[id as usize]).max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    occ.pose.point_to_world(tip)
}

#[test]
fn retained_local_meshes_follow_occurrence_revisions_and_recover_named_cuts() {
    let p = Project(std::env::temp_dir().join(format!("forge-fea-retained-{}", std::process::id())));
    fs::create_dir_all(&p.0).unwrap();
    p.put("analysis.fg", MANIFEST);
    p.put("scene.fg", SCENE);
    p.put("kit.fg", KIT);
    let study = STUDY.replace("min_quality = 0.18", "min_quality = 0.10");
    for label in ["front", "back"] {
        p.put(&format!("{label}.fg"), PLATE);
        p.put(&format!("{label}_study.fg"), &study.replace("shell_plate.fg", &format!("{label}.fg")));
    }
    let mut cache = AssemblyCache::default();
    let base = p.update(&mut cache).unwrap();
    assert_eq!((base.remeshed, base.reused, base.occurrences.len()), (2, 0, 4));
    assert_eq!((base.reference, base.suppressed, base.unassigned), (1, 1, 0));
    let initial_tip = rim_tip(&base, "kit.front_b");
    assert!((initial_tip.x + 11.).abs() < 1e-8 && (initial_tip.y - 129.).abs() < 1e-8);
    p.put("scene.fg", &SCENE.replace("(5,10,20), x: (0,1,0)", "(14,30,42), x: (0,-1,0)"));
    let moved = p.update(&mut cache).unwrap();
    assert_ne!(moved.signature(), base.signature());
    assert_eq!((moved.remeshed, moved.reused), (0, 2));
    for label in ["front", "back"] {
        assert!(Arc::ptr_eq(definition(&base, label), definition(&moved, label)));
    }
    let tip = rim_tip(&moved, "kit.front_b");
    assert!((tip.x - 30.).abs() < 1e-8 && (tip.y + 89.).abs() < 1e-8);
    let offset = PLATE.replace("width / 2", "39");
    p.put("front.fg", &offset);
    let revised = p.update(&mut cache).unwrap();
    assert_ne!(revised.signature(), moved.signature());
    assert_eq!((revised.remeshed, revised.reused), (1, 1));
    assert!(Arc::ptr_eq(definition(&moved, "back"), definition(&revised, "back")));
    for name in ["kit.front_a", "kit.front_b"] {
        assert!((rim_tip(&revised, name).y - rim_tip(&moved, name).y + 9.).abs() < 1e-8);
    }
    assert_eq!(rim_tip(&revised, "kit.back_a"), rim_tip(&moved, "kit.back_a"));

    p.put("front.fg", &offset.replace("clearance =", "different_cut ="));
    let error = p.update(&mut cache).expect_err("stale cut was accepted");
    assert!(error.contains("clearance"), "{error}");
    p.put("front.fg", &offset);
    let recovered = p.update(&mut cache).unwrap();
    assert_eq!(recovered.signature(), revised.signature());
    assert_eq!(rim_tip(&recovered, "kit.front_b"), rim_tip(&revised, "kit.front_b"));

    let front_recipe = study.replace("shell_plate.fg", "front.fg");
    p.put("front_study.fg", &front_recipe.replace("210000", "200000"));
    let material = p.update(&mut cache).unwrap();
    assert_ne!(material.signature(), recovered.signature());
    assert_eq!((material.remeshed, material.reused), (1, 1));
    assert_eq!(definition(&material, "front").mesh.material[0], 200000.);
    assert_eq!(definition(&material, "back").mesh.material[0], 210000.);

    let ambiguous = MANIFEST.replace("back_study.fg", "./front_study.fg");
    let error = cache
        .update(&p.0.join("analysis.fg"), &ambiguous)
        .unwrap_err();
    assert!(error.contains("multiple shell studies target the same part"), "{error}");
    let restored = p.update(&mut cache).unwrap();
    assert_eq!(restored.signature(), material.signature());
    assert_eq!((restored.remeshed, restored.reused), (0, 2));
}

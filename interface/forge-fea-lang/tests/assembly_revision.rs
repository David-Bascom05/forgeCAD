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
    let tip = ids
        .iter()
        .map(|&id| mesh.points[id as usize])
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    occ.pose.point_to_world(tip)
}

fn project(name: &str) -> Project {
    let p = Project(forge_dirs::temp_dir().join(format!("forge-fea-{name}-{}", forge_dirs::process_id())));
    fs::create_dir_all(&p.0).unwrap();
    p.put("analysis.fg", MANIFEST);
    p.put("scene.fg", SCENE);
    p.put("kit.fg", KIT);
    let study = STUDY.replace("min_quality = 0.18", "min_quality = 0.10");
    for label in ["front", "back"] {
        p.put(&format!("{label}.fg"), PLATE);
        p.put(
            &format!("{label}_study.fg"),
            &study.replace("shell_plate.fg", &format!("{label}.fg")),
        );
    }
    p
}

#[test]
fn retained_local_meshes_follow_occurrence_revisions_and_recover_named_cuts() {
    let p = project("retained");
    let study = STUDY.replace("min_quality = 0.18", "min_quality = 0.10");
    let mut cache = AssemblyCache::default();
    let base = p.update(&mut cache).unwrap();
    assert_eq!((base.remeshed, base.reused, base.occurrences.len()), (2, 0, 4));
    assert_eq!((base.reference, base.suppressed, base.unassigned), (1, 1, 0));
    assert!(!base.placement_incremental);
    // Transfer the retained solve between the same sort of independent workers
    // as the desktop/browser editor, then check geometry against a cold pass.
    let project = &p;
    let resume = move || {
        let warm = project.update(&mut cache).unwrap();
        (cache, warm)
    };
    #[cfg(not(target_os = "wasi"))]
    let (mut cache, warm) = std::thread::scope(|scope| scope.spawn(resume).join().unwrap());
    // The WASI runner has a single thread. Exercise the same ownership transfer and geometry.
    #[cfg(target_os = "wasi")]
    let (mut cache, warm) = resume();
    assert!(warm.placement_incremental);
    assert!(Arc::ptr_eq(&base.occurrences, &warm.occurrences));
    assert_eq!(warm.placement_parts_built, 0);
    assert_eq!(base.signature(), warm.signature());
    let fork = p.update(&mut cache.clone()).unwrap();
    assert!(!fork.placement_incremental);
    assert!(!Arc::ptr_eq(&warm.occurrences, &fork.occurrences));
    assert_eq!((fork.remeshed, fork.reused), (0, 2));
    assert_eq!(fork.signature(), warm.signature());
    let initial_tip = rim_tip(&base, "kit.front_b");
    assert!((initial_tip.x + 11.).abs() < 1e-8 && (initial_tip.y - 129.).abs() < 1e-8);
    p.put(
        "scene.fg",
        &SCENE.replace("(5,10,20), x: (0,1,0)", "(14,30,42), x: (0,-1,0)"),
    );
    let moved = p.update(&mut cache).unwrap();
    assert_ne!(moved.signature(), base.signature());
    assert!(moved.placement_ground_pose_update);
    assert_eq!(moved.placement_parts_built, 0);
    assert!(!Arc::ptr_eq(&warm.occurrences, &moved.occurrences));
    assert_eq!(
        moved.signature(),
        p.update(&mut AssemblyCache::default()).unwrap().signature()
    );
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
    assert!(!revised.placement_incremental);
    assert!(revised.placement_parts_built > 0);
    assert_eq!(
        revised.signature(),
        p.update(&mut AssemblyCache::default()).unwrap().signature()
    );
    assert_eq!((revised.remeshed, revised.reused), (1, 1));
    assert!(Arc::ptr_eq(
        definition(&moved, "back"),
        definition(&revised, "back")
    ));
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
    assert_eq!(
        rim_tip(&recovered, "kit.front_b"),
        rim_tip(&revised, "kit.front_b")
    );

    let front_recipe = study.replace("shell_plate.fg", "front.fg");
    p.put("front_study.fg", &front_recipe.replace("210000", "200000"));
    let material = p.update(&mut cache).unwrap();
    assert_ne!(material.signature(), recovered.signature());
    assert!(Arc::ptr_eq(&material.occurrences, &recovered.occurrences));
    assert_eq!((material.remeshed, material.reused), (1, 1));
    assert_eq!(definition(&material, "front").mesh.material[0], 200000.);
    assert_eq!(definition(&material, "back").mesh.material[0], 210000.);

    let ambiguous = MANIFEST.replace("back_study.fg", "./front_study.fg");
    let error = cache.update(&p.0.join("analysis.fg"), &ambiguous).unwrap_err();
    assert!(
        error.contains("multiple shell studies target the same part"),
        "{error}"
    );
    let restored = p.update(&mut cache).unwrap();
    assert_eq!(restored.signature(), material.signature());
    assert_eq!((restored.remeshed, restored.reused), (0, 2));
}

#[test]
fn same_length_step_revision_invalidates_all_occurrences_and_rebinds_only_its_mesh() {
    let p = project("imported-revision");
    let plate = include_str!("../../../examples/structural/imported_plate/plate.step");
    let wrapper = include_str!("../../../examples/structural/imported_plate/imported.fg");
    let study = include_str!("../../../examples/structural/imported_plate/study.fg")
        .replace("imported.fg", "front.fg");
    p.put("front.fg", wrapper);
    p.put("front_study.fg", &study);
    p.put("plate.step", plate);
    let mut cache = AssemblyCache::default();
    let base = p.update(&mut cache).unwrap();
    let unchanged = p.update(&mut cache).unwrap();
    assert_eq!((unchanged.remeshed, unchanged.reused), (0, 2));

    // Move the cylinder axis, both rim centers and the seam vertices together.
    let moved = plate
        .replace("(29.,6.,", "(29.,9.,")
        .replace("(33.,6.,", "(33.,9.,");
    assert_eq!(moved.len(), plate.len());
    assert_ne!(moved, plate);
    p.put("plate.step", &moved);
    assert!(!unchanged.dependencies.current());
    let error = p.update(&mut cache).unwrap_err();
    assert!(error.contains("bore_center_mm"), "{error}");
    p.put("front_study.fg", &study.replace("(29, 6, 1.5)", "(29, 9, 1.5)"));
    let rebound = p.update(&mut cache).unwrap();
    assert_eq!((rebound.remeshed, rebound.reused), (1, 1));
    assert!(Arc::ptr_eq(
        definition(&base, "back"),
        definition(&rebound, "back")
    ));
    assert_ne!(base.signature(), rebound.signature());
    assert_eq!(
        rebound.signature(),
        p.update(&mut AssemblyCache::default()).unwrap().signature()
    );
    for name in ["kit.front_a", "kit.front_b"] {
        // The kit rotates local +Y to world -X.
        let delta = rim_tip(&rebound, name) - rim_tip(&base, name);
        assert!((delta.x + 3.).abs() < 1e-8 && delta.y.abs() < 1e-8 && delta.z.abs() < 1e-8);
    }
}

#[test]
fn portable_placement_cache_follows_a_rebound_manifest_path() {
    let first = project("placement-first");
    let second = project("placement-second");
    // Same authored manifest, same-length edit to a child in its new parent.
    second.put("kit.fg", &KIT.replace("(85,0,10)", "(95,0,10)"));
    let mut cache = AssemblyCache::default();
    let initial = first.update(&mut cache).unwrap();
    let rebound = second.update(&mut cache).unwrap();
    assert_ne!(initial.signature(), rebound.signature());
    assert!(!rebound.placement_incremental);
    assert_eq!(
        rebound.signature(),
        second.update(&mut AssemblyCache::default()).unwrap().signature()
    );
    let regular = second.update(&mut cache).unwrap();
    assert!(regular.placement_incremental);
    assert_eq!(regular.placement_parts_built, 0);
    assert_eq!(regular.signature(), rebound.signature());

    second.put("kit.fg", KIT);
    assert!(!regular.dependencies.current());
    let child_changed = second.update(&mut cache).unwrap();
    assert!(!child_changed.placement_incremental);
    assert_eq!(child_changed.signature(), initial.signature());
}

#[cfg(unix)]
#[test]
fn portable_placement_cache_revalidates_a_child_alias() {
    use std::os::unix::fs::symlink;
    let p = project("placement-child-alias");
    fs::rename(p.0.join("kit.fg"), p.0.join("kit-a.fg")).unwrap();
    p.put("kit-b.fg", &KIT.replace("(85,0,10)", "(95,0,10)"));
    let alias = p.0.join("kit.fg");
    symlink("kit-a.fg", &alias).unwrap();
    let mut cache = AssemblyCache::default();
    let first = p.update(&mut cache).unwrap();
    let warm = p.update(&mut cache).unwrap();
    assert!(warm.placement_incremental);
    assert_eq!(warm.signature(), first.signature());
    assert!(warm.dependencies.current());

    fs::remove_file(&alias).unwrap();
    symlink("kit-b.fg", &alias).unwrap();
    assert!(!warm.dependencies.current());
    let revised = p.update(&mut cache).unwrap();
    assert!(!revised.placement_incremental);
    assert_ne!(revised.signature(), warm.signature());
    assert_eq!(
        revised.signature(),
        p.update(&mut AssemblyCache::default()).unwrap().signature()
    );
}

#[test]
fn edited_diagonal_reaches_both_instances_of_its_definition() {
    let p = project("swap-shared");
    let mut cache = AssemblyCache::default();
    let base = p.update(&mut cache).unwrap();
    let original = definition(&base, "front");
    let study = fs::read_to_string(p.0.join("front_study.fg")).unwrap();
    let (element, slot) = (24, 3);
    let neighbor = original.edge_swap(element, slot).unwrap().neighbor;
    let edited = forge_fea_lang::append_edge_swap(&study, original, element, slot).unwrap();
    p.put("front_study.fg", &edited);
    let changed = p.update(&mut cache).unwrap();
    assert_eq!((changed.remeshed, changed.reused), (1, 1));
    assert!(Arc::ptr_eq(
        definition(&base, "back"),
        definition(&changed, "back")
    ));
    let updated = definition(&changed, "front");
    assert_eq!(original.mesh.points, updated.mesh.points);
    assert_eq!(original.mesh.sets, updated.mesh.sets);
    let changed_ids: Vec<_> = original
        .mesh
        .triangles
        .iter()
        .zip(&updated.mesh.triangles)
        .enumerate()
        .filter_map(|(i, (before, after))| (before != after).then_some(i + 1))
        .collect();
    let mut expected = [element, neighbor];
    expected.sort_unstable();
    assert_eq!(changed_ids, expected);
    for name in ["kit.front_a", "kit.front_b"] {
        let placed = changed.occurrences.iter().find(|occ| occ.name == name).unwrap();
        assert!(Arc::ptr_eq(
            &changed.definitions[placed.definition].preview,
            updated
        ));
        assert_eq!(rim_tip(&base, name), rim_tip(&changed, name));
    }
    assert_eq!(
        changed.signature(),
        p.update(&mut AssemblyCache::default()).unwrap().signature()
    );
    // a CAD change no longer fails the study: the swap reattaches by place or says why not
    p.put("front.fg", &PLATE.replace("width / 2", "39"));
    let moved = p.update(&mut cache).unwrap();
    let controls = &definition(&moved, "front").controls;
    assert_eq!(controls.len(), 1);
    assert_eq!(controls[0].control.kind, forge_fea_lang::mesh_control::Kind::Swap);
    p.put("front.fg", PLATE);
    assert_eq!(changed.signature(), p.update(&mut cache).unwrap().signature());
}

#[test]
fn shared_edge_bisection_updates_every_placed_midpoint_and_survives_cache_recovery() {
    let p = project("split-shared");
    let mut cache = AssemblyCache::default();
    let base = p.update(&mut cache).unwrap();
    let original = definition(&base, "front");
    let source = fs::read_to_string(p.0.join("front_study.fg")).unwrap();
    let (element, slot) = (24, 3);
    let tri = original.mesh.triangles[element - 1];
    let [a, b] = [tri[slot - 1], tri[slot % 3]];
    let original_mid = original.mesh.points[a as usize].lerp(original.mesh.points[b as usize], 0.5);
    let parents: Vec<_> = original
        .mesh
        .triangles
        .iter()
        .enumerate()
        .filter(|(_, t)| t.contains(&a) && t.contains(&b))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(parents.len(), 2);
    let edited = forge_fea_lang::append_edge_split(&source, original, element, slot).unwrap();
    p.put("front_study.fg", &edited);
    let changed = p.update(&mut cache).unwrap();
    let updated = definition(&changed, "front");
    assert_eq!(
        (changed.remeshed, changed.reused, changed.placement_parts_built),
        (1, 1, 0)
    );
    assert!(Arc::ptr_eq(
        definition(&base, "back"),
        definition(&changed, "back")
    ));
    assert_eq!(updated.mesh.points.len(), original.mesh.points.len() + 1);
    assert_eq!(updated.mesh.triangles.len(), original.mesh.triangles.len() + 2);
    let mid = original.mesh.points.len() as u32;
    assert_eq!(updated.mesh.points[..mid as usize], original.mesh.points);
    assert!(updated.mesh.points[mid as usize].distance(original_mid) < 1e-12);
    assert_eq!(original.mesh.sets, updated.mesh.sets);
    assert_eq!(original.mesh.material, updated.mesh.material);
    for (i, old) in original.mesh.triangles.iter().enumerate() {
        if !parents.contains(&i) {
            assert_eq!(updated.mesh.triangles[i], *old);
        }
    }
    let mut expected_children = Vec::new();
    for &parent in &parents {
        let p = original.mesh.triangles[parent];
        let opposite = *p.iter().find(|&&i| i != a && i != b).unwrap();
        let mut pair = [[mid, a, opposite], [mid, b, opposite]];
        for tri in &mut pair {
            tri.sort_unstable();
        }
        expected_children.extend(pair);
    }
    let mut actual_children: Vec<_> = updated
        .mesh
        .triangles
        .iter()
        .filter(|t| t.contains(&mid))
        .map(|&t| {
            let mut v = t;
            v.sort_unstable();
            v
        })
        .collect();
    expected_children.sort_unstable();
    actual_children.sort_unstable();
    assert_eq!(actual_children, expected_children);
    let counts = |s: &AssemblyPreview| {
        s.occurrences.iter().fold((0, 0), |(n, k), occ| {
            let mesh = &s.definitions[occ.definition].preview.mesh;
            (n + mesh.points.len(), k + mesh.triangles.len())
        })
    };
    let (nodes, elements) = counts(&base);
    assert_eq!(counts(&changed), (nodes + 2, elements + 4));
    for (name, dx) in [("kit.front_a", 0.), ("kit.front_b", 85.)] {
        let placed = changed.occurrences.iter().find(|occ| occ.name == name).unwrap();
        assert!(Arc::ptr_eq(
            &changed.definitions[placed.definition].preview,
            updated
        ));
        // The fixture rotates the kit by +90° about Z and nests both plate offsets.
        let expected = Point3::new(
            5. - original_mid.y,
            10. + dx + original_mid.x,
            30. + original_mid.z,
        );
        assert!(
            placed
                .pose
                .point_to_world(updated.mesh.points[mid as usize])
                .distance(expected)
                < 1e-12
        );
        assert_eq!(rim_tip(&base, name), rim_tip(&changed, name));
    }
    let unchanged = p.update(&mut cache).unwrap();
    assert_eq!((unchanged.remeshed, unchanged.reused), (0, 2));
    assert_eq!(unchanged.signature(), changed.signature());
    assert_eq!(
        p.update(&mut AssemblyCache::default()).unwrap().signature(),
        changed.signature()
    );
    p.put("front.fg", &PLATE.replace("width / 2", "39"));
    let moved = p.update(&mut cache).unwrap();
    let controls = &definition(&moved, "front").controls;
    assert_eq!(controls.len(), 1);
    assert_eq!(
        controls[0].control.kind,
        forge_fea_lang::mesh_control::Kind::Split
    );
    p.put("front.fg", PLATE);
    assert_eq!(p.update(&mut cache).unwrap().signature(), changed.signature());
    p.put("front_study.fg", &source);
    let undone = p.update(&mut cache).unwrap();
    assert_eq!(undone.signature(), base.signature());
    assert_eq!(counts(&undone), counts(&base));
}

#[test]
fn changing_assigned_parts_reindexes_the_inventory_and_a_bad_recipe_preserves_it() {
    let p = project("assignment-membership");
    let mut cache = AssemblyCache::default();
    let both = p.update(&mut cache).unwrap();
    let path = p.0.join("analysis.fg");
    let only_front = MANIFEST.replace(", back: \"back_study.fg\"", "");
    let partial = cache.update(&path, &only_front).unwrap();
    assert_eq!((partial.occurrences.len(), partial.unassigned), (2, 2));
    assert!(!Arc::ptr_eq(&both.occurrences, &partial.occurrences));
    assert_eq!(
        partial.signature(),
        AssemblyCache::default()
            .update(&path, &only_front)
            .unwrap()
            .signature()
    );
    let recipe = fs::read_to_string(p.0.join("front_study.fg")).unwrap();
    p.put(
        "front_study.fg",
        &recipe.replace("hole_feature = \"clearance\"", "hole_feature = \"missing\""),
    );
    assert!(cache.update(&path, &only_front).is_err());
    p.put("front_study.fg", &recipe);
    let restored = cache.update(&path, &only_front).unwrap();
    assert!(Arc::ptr_eq(&partial.occurrences, &restored.occurrences));
    assert_eq!(partial.signature(), restored.signature());
    let relabelled = only_front.replace("front: ", "renamed: ");
    let renamed = cache.update(&path, &relabelled).unwrap();
    assert_eq!(renamed.definitions[0].label, "renamed");
    assert!(Arc::ptr_eq(&partial.occurrences, &renamed.occurrences));
    assert_eq!(
        renamed.signature(),
        AssemblyCache::default()
            .update(&path, &relabelled)
            .unwrap()
            .signature()
    );
    let full = p.update(&mut cache).unwrap();
    assert!(!Arc::ptr_eq(&renamed.occurrences, &full.occurrences));
    assert_eq!(both.signature(), full.signature());
}

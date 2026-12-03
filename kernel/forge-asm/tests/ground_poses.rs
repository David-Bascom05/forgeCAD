//! Exact update of independent grounded roots; a refusal leaves the retained document untouched.
use forge_asm::*;
use forge_math::{Frame, Point3, UnitVec3, Vec3};

fn posed(x: f64, y: f64, z: f64, angle_hint: f64) -> Frame {
    Frame::from_zx(Point3::new(x, y, z), UnitVec3::Z, Vec3::new(1., angle_hint, 0.)).unwrap()
}

fn part(id: u64, pose: Frame) -> Instance {
    Instance::part(id, PartRef::new("plate", 0), pose).grounded()
}

fn sub(id: u64, doc: &str, pose: Frame) -> Instance {
    Instance {
        of: Component::Assembly(DocId(doc.into())),
        ..part(id, pose)
    }
}

fn fixture() -> (Assembly, Catalog) {
    let mut catalog = Catalog::default();
    catalog
        .parts
        .insert((DocId("plate".into()), 0), PartInfo::default());
    let local = Assembly {
        instances: vec![
            part(19, posed(2., 4., 1., -0.43)),
            part(2, posed(0., -3., 5., 0.7)),
        ],
        ..Default::default()
    };
    catalog.assemblies.insert(DocId("leaf".into()), local);
    catalog.assemblies.insert(
        DocId("kit".into()),
        Assembly {
            instances: vec![sub(17, "leaf", posed(7., 4., 1., 0.31)), part(3, Frame::WORLD)],
            ..Default::default()
        },
    );
    (
        Assembly {
            instances: vec![
                sub(100, "kit", Frame::WORLD),
                part(1, Frame::WORLD),
                Instance {
                    reference: true,
                    ..sub(7, "kit", Frame::WORLD)
                },
            ],
            ..Default::default()
        },
        catalog,
    )
}

fn bits(f: Frame) -> Vec<u64> {
    [f.origin.to_vec(), f.x().get(), f.y().get(), f.z().get()]
        .into_iter()
        .flat_map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
        .collect()
}

fn exact(expected: &Solution, actual: &Solution) {
    assert_eq!(expected, actual);
    for ((_, a), (_, b)) in expected.poses.iter().zip(&actual.poses) {
        assert_eq!(bits(*a), bits(*b));
    }
    for (a, b) in expected.occurrences.iter().zip(&actual.occurrences) {
        assert_eq!(bits(a.pose), bits(b.pose));
    }
}

#[test]
fn repeated_rotated_ground_edits_match_cold_top_level_and_nested_frames() {
    let (mut asm, catalog) = fixture();
    let opts = Options { threads: 1 };
    let mut live = Solver::new(asm.clone(), &catalog, opts);
    assert!(live.try_ground_pose_update(&asm));
    for t in [0.37, -0.51, -0., 1.17, 0.37, 0.] {
        asm.instances[0].pose = posed(5. * t, -4.1, 17., t);
        asm.instances[1].pose = Frame::WORLD.with_origin(Point3::new(t, 3.1, -7.));
        asm.instances[2].pose = posed(9., 23. * t, -8., 0.3 - t);
        assert!(live.try_ground_pose_update(&asm));
        exact(&solve(&asm, &catalog, &opts), live.solution());
        for (expected, actual) in asm.instances.iter().zip(&live.assembly().instances) {
            assert_eq!(bits(expected.pose), bits(actual.pose));
        }
    }
    // Only the sign of a zero changes in the written seed.
    asm.instances[1].pose.origin.x = -0.;
    assert!(live.try_ground_pose_update(&asm));
    assert_eq!(
        live.assembly().instances[1].pose.origin.x.to_bits(),
        (-0_f64).to_bits()
    );
    exact(&solve(&asm, &catalog, &opts), live.solution());
}

#[test]
fn refused_pose_revisions_are_atomic_and_full_solve_still_handles_them() {
    let (asm, catalog) = fixture();
    let opts = Options { threads: 1 };
    let mut live = Solver::new(asm.clone(), &catalog, opts);
    let expected = live.solution().clone();
    let mut changes = Vec::new();
    let mut edited = asm.clone();
    edited.instances[0].pose = posed(13., 4., 9., 0.7);
    let mut dupe = edited.clone();
    dupe.instances[2].id = dupe.instances[0].id;
    changes.push(dupe);
    let mut reordered = edited.clone();
    reordered.instances.swap(1, 2);
    changes.push(reordered);
    let mut suppressed = edited.clone();
    suppressed.instances[2].suppressed = true;
    changes.push(suppressed);
    let mut different_part = edited.clone();
    different_part.instances[1].of = Component::Part(PartRef::new("other", 0));
    changes.push(different_part);
    let mut linked = edited.clone();
    linked.joints.push(Joint::new(
        2,
        JointKind::Fastened,
        End::local(&[1], Frame::WORLD),
        End::local(&[7], Frame::WORLD),
    ));
    changes.push(linked);
    for changed in changes {
        assert!(!live.try_ground_pose_update(&changed));
        exact(&expected, live.solution());
        assert_eq!(live.assembly(), &asm);
        let mut fallback = Solver::new(asm.clone(), &catalog, opts);
        exact(&solve(&changed, &catalog, &opts), fallback.set_assembly(changed));
    }
    edited.instances[2].pose.origin.x = f64::NAN;
    assert!(!live.try_ground_pose_update(&edited));
    exact(&expected, live.solution());
    for suppressed in [true, false] {
        let mut base = asm.clone();
        base.instances[1].suppressed = suppressed;
        base.instances[1].ground = false;
        let mut retained = Solver::new(base.clone(), &catalog, opts);
        let before = retained.solution().clone();
        base.instances[1].pose = posed(1., 2., 3., 4.);
        assert!(!retained.try_ground_pose_update(&base));
        exact(&before, retained.solution());
    }
}

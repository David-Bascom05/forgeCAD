//! Flexible subassemblies (`Assembly::flexible`): solved in the parent, not placed rigid. With
//! nothing in the parent moving it, every occurrence is where the rigid placement puts it (paths
//! and all); a parent joint on a body inside it moves what its own joints leave free; placed by a
//! parent joint on it as a whole it lands where the rigid one does; one with nothing grounded
//! stays rigid, said; and the result doesn't depend on threads.

mod common;
use common::*;
use forge_asm::*;
use forge_math::{Frame, dmath};

fn sub(id: u64, doc: &str, pose: Frame) -> Instance {
    Instance {
        of: Component::Assembly(DocId(doc.into())),
        ..inst(id, pose)
    }
}

/// A door: a frame (grounded) and a leaf on a hinge about the frame's z, the hinge left free.
fn project() -> Catalog {
    let mut c = catalog();
    c.assemblies.insert(
        DocId("door".into()),
        Assembly {
            instances: vec![inst(1, Frame::WORLD).grounded(), inst(2, at(0.0, 0.0, 0.0))],
            joints: vec![joint(
                1,
                JointKind::Revolute,
                (2, Frame::WORLD),
                (1, Frame::WORLD),
            )],
            ..Assembly::default()
        },
    );
    // a door with nothing grounded: it can't be inlined
    c.assemblies.insert(
        DocId("loose".into()),
        Assembly {
            instances: vec![inst(1, Frame::WORLD), inst(2, at(5.0, 0.0, 0.0))],
            ..Assembly::default()
        },
    );
    c
}

fn occ(sol: &Solution, path: &[u64]) -> Frame {
    let path: Path = path.iter().map(|&i| InstanceId(i)).collect();
    sol.occurrences
        .iter()
        .find(|o| o.path == path)
        .unwrap_or_else(|| {
            panic!(
                "no {path:?} in {:?}",
                sol.occurrences.iter().map(|o| &o.path).collect::<Vec<_>>()
            )
        })
        .pose
}

fn close(a: Frame, b: Frame) -> bool {
    let d = a.inverse().compose(&b);
    d.origin.to_vec().length() < 1e-6
        && (d.z().get().z - 1.0).abs() < 1e-9
        && (d.x().get().x - 1.0).abs() < 1e-9
}

fn paths(sol: &Solution) -> Vec<Path> {
    let mut p: Vec<Path> = sol.occurrences.iter().map(|o| o.path.clone()).collect();
    p.sort();
    p
}

#[test]
fn with_nothing_moving_it_a_flexible_sub_is_where_the_rigid_one_is() {
    let c = project();
    let placed = rz(p(100.0, 20.0, 0.0), 0.4);
    let rigid = Assembly {
        instances: vec![
            sub(10, "door", placed).grounded(),
            inst(11, at(0.0, 0.0, -50.0)).grounded(),
        ],
        ..Assembly::default()
    };
    let flexible = Assembly {
        flexible: vec![InstanceId(10)],
        ..rigid.clone()
    };
    let (r, f) = (
        solve(&rigid, &c, &Options::default()),
        solve(&flexible, &c, &Options::default()),
    );
    assert_eq!(f.errors().count(), 0, "{:?}", f.diagnostics);
    assert_eq!(paths(&r), paths(&f));
    for o in &r.occurrences {
        let ids: Vec<u64> = o.path.iter().map(|i| i.0).collect();
        assert!(close(o.pose, occ(&f, &ids)), "{ids:?}");
    }
    // the subassembly keeps its own pose
    assert!(close(f.pose(InstanceId(10)).unwrap(), placed));
}

#[test]
fn a_parent_joint_on_the_leaf_turns_the_hinge() {
    let c = project();
    let hinge = p(100.0, 0.0, 0.0);
    let sixty = dmath::PI / 3.0;
    let asm = |flex: bool| Assembly {
        instances: vec![
            sub(10, "door", at(100.0, 0.0, 0.0)).grounded(),
            inst(11, rz(hinge, sixty)).grounded(),
        ],
        joints: vec![Joint::new(
            20,
            JointKind::Fastened,
            End::local(&[10, 2], Frame::WORLD),
            End::local(&[11], Frame::WORLD),
        )],
        flexible: if flex { vec![InstanceId(10)] } else { vec![] },
        ..Assembly::default()
    };
    // rigid: the leaf can't turn; the parent's joint can't be met
    let r = solve(&asm(false), &c, &Options::default());
    assert!(r.errors().count() > 0, "{:?}", r.diagnostics);
    // flexible: the hinge turns sixty degrees, the frame stays
    let f = solve(&asm(true), &c, &Options::default());
    assert_eq!(f.errors().count(), 0, "{:?}", f.diagnostics);
    assert!(
        close(occ(&f, &[10, 2]), rz(hinge, sixty)),
        "{:?}",
        occ(&f, &[10, 2])
    );
    assert!(close(occ(&f, &[10, 1]), at(100.0, 0.0, 0.0)));
    // the same on one thread and many
    let one = solve(&asm(true), &c, &Options { threads: 1 });
    let many = solve(&asm(true), &c, &Options { threads: 4 });
    assert_eq!(
        one.occurrences
            .iter()
            .map(|o| (o.path.clone(), o.pose))
            .collect::<Vec<_>>(),
        many.occurrences
            .iter()
            .map(|o| (o.path.clone(), o.pose))
            .collect::<Vec<_>>()
    );
}

#[test]
fn placed_by_a_parent_joint_on_it_as_a_whole_it_lands_where_the_rigid_one_does() {
    let c = project();
    let asm = |flex: bool| Assembly {
        instances: vec![inst(11, Frame::WORLD).grounded(), sub(10, "door", Frame::WORLD)],
        joints: vec![Joint::new(
            20,
            JointKind::Fastened,
            End::local(&[10], Frame::WORLD),
            End::local(&[11], rz(p(50.0, 10.0, 0.0), 0.7)),
        )],
        flexible: if flex { vec![InstanceId(10)] } else { vec![] },
        ..Assembly::default()
    };
    let (r, f) = (
        solve(&asm(false), &c, &Options::default()),
        solve(&asm(true), &c, &Options::default()),
    );
    assert_eq!(f.errors().count(), 0, "{:?}", f.diagnostics);
    for path in [[10, 1], [10, 2]] {
        assert!(close(occ(&r, &path), occ(&f, &path)), "{path:?}");
    }
    assert!(close(
        f.pose(InstanceId(10)).unwrap(),
        rz(p(50.0, 10.0, 0.0), 0.7)
    ));
}

#[test]
fn one_with_nothing_grounded_stays_rigid_and_says_why() {
    let c = project();
    let asm = Assembly {
        instances: vec![sub(10, "loose", at(0.0, 0.0, 0.0)).grounded()],
        flexible: vec![InstanceId(10)],
        ..Assembly::default()
    };
    let f = solve(&asm, &c, &Options::default());
    let d: Vec<&str> = f.diagnostics.iter().map(|d| d.name()).collect();
    assert!(d.contains(&"FlexibleRigid"), "{d:?}");
    assert!(close(occ(&f, &[10, 2]), at(5.0, 0.0, 0.0)));
}

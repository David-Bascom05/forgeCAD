//! Inverse kinematics (`ik.rs`) against closed-form solutions of standard arms:
//! - planar 2R and 3R (position, then position and angle)
//! - a 6R anthropomorphic arm with a spherical wrist (its arm angles in closed form)
//! - a 7-joint redundant arm, whose null space keeps it within its limits
//! - each reason a target has no solution, and the same answer every run

use forge_math::{Frame, Point3, dmath};
use forge_urdf::ik::{Chain, ChainJoint, JointKind, Reason, Target, Tolerance, turn};
use std::f64::consts::PI;

fn joint(name: &str, at: [f64; 3], axis: [f64; 3], limit: Option<(f64, f64)>) -> ChainJoint {
    ChainJoint {
        name: name.into(),
        kind: JointKind::Revolute,
        origin: Frame::WORLD.with_origin(Point3::new(at[0], at[1], at[2])),
        axis,
        limit,
        mimic: None,
    }
}

fn at(x: f64, y: f64, z: f64) -> Frame {
    Frame::WORLD.with_origin(Point3::new(x, y, z))
}

const L1: f64 = 300.0;
const L2: f64 = 200.0;

/// Two links in the xy plane, both joints about z.
fn planar2() -> Chain {
    Chain {
        joints: vec![
            joint("shoulder", [0.0; 3], [0.0, 0.0, 1.0], Some((-PI, PI))),
            joint("elbow", [L1, 0.0, 0.0], [0.0, 0.0, 1.0], Some((-PI, PI))),
        ],
        tool: at(L2, 0.0, 0.0),
    }
}

/// The 2R's closed form: (shoulder, elbow) for both elbows.
fn planar2_closed(x: f64, y: f64) -> [[f64; 2]; 2] {
    let c2 = (x * x + y * y - L1 * L1 - L2 * L2) / (2.0 * L1 * L2);
    let t2 = dmath::acos(c2.clamp(-1.0, 1.0));
    let one = |t2: f64| {
        let t1 = dmath::atan2(y, x) - dmath::atan2(L2 * dmath::sin(t2), L1 + L2 * dmath::cos(t2));
        [t1, t2]
    };
    [one(t2), one(-t2)]
}

fn wrap(a: f64) -> f64 {
    let w = (a + PI).rem_euclid(2.0 * PI) - PI;
    if w <= -PI + 1e-12 { w + 2.0 * PI } else { w }
}

fn tight() -> Tolerance {
    Tolerance::default()
}

#[test]
fn a_planar_2r_meets_its_closed_form() {
    let c = planar2();
    for (k, (x, y)) in [
        (350.0, 120.0),
        (-100.0, 250.0),
        (120.0, -300.0),
        (450.0, 0.0),
        (0.0, 150.0),
    ]
    .into_iter()
    .enumerate()
    {
        let both = planar2_closed(x, y);
        // started near the elbow-up answer, it gives that one
        let want = both[k % 2];
        let start = [want[0] + 0.2, want[1] - 0.2];
        let s = c.solve(
            &Target {
                pos: Point3::new(x, y, 0.0),
                rot: None,
            },
            &start,
            tight(),
        );
        assert!(s.reachable, "({x}, {y}): {:?}", s.reason);
        assert!(s.pos_err < 1e-6, "{}", s.pos_err);
        for i in 0..2 {
            assert!(
                (wrap(s.q[i] - want[i])).abs() < 1e-6,
                "({x}, {y}) joint {i}: {:?} vs {want:?}",
                s.q
            );
        }
        // position in a plane with 2 joints: redundancy none (3 rows, 2 variables)
        assert_eq!(s.redundancy, 0);
    }
}

#[test]
fn a_planar_3r_meets_its_closed_form_with_its_angle() {
    const L3: f64 = 80.0;
    let c = Chain {
        joints: vec![
            joint("j1", [0.0; 3], [0.0, 0.0, 1.0], None),
            joint("j2", [L1, 0.0, 0.0], [0.0, 0.0, 1.0], None),
            joint("j3", [L2, 0.0, 0.0], [0.0, 0.0, 1.0], None),
        ],
        tool: at(L3, 0.0, 0.0),
    };
    for (x, y, phi) in [
        (300.0f64, 200.0f64, 0.4f64),
        (-150.0, 260.0, 2.0),
        (420.0, -60.0, -0.7),
    ] {
        // the wrist point, then the 2R, then the angle left
        let (wx, wy) = (x - L3 * dmath::cos(phi), y - L3 * dmath::sin(phi));
        let [t1, t2] = planar2_closed(wx, wy)[0];
        let want = [t1, t2, phi - t1 - t2];
        let rot = turn([0.0, 0.0, 1.0], phi);
        let start = [t1 + 0.15, t2 - 0.1, want[2] + 0.1];
        let s = c.solve(
            &Target {
                pos: Point3::new(x, y, 0.0),
                rot: Some(rot),
            },
            &start,
            tight(),
        );
        assert!(s.reachable, "{:?}", s.reason);
        assert!(
            s.pos_err < 1e-6 && s.rot_err < 1e-8,
            "{} {}",
            s.pos_err,
            s.rot_err
        );
        for i in 0..3 {
            assert!(
                wrap(s.q[i] - want[i]).abs() < 1e-6,
                "joint {i}: {:?} vs {want:?}",
                s.q
            );
        }
    }
}

/// An anthropomorphic 6R: base yaw (z), shoulder and elbow pitch (y), a spherical wrist
/// (roll x, pitch y, roll x) at the forearm's end, the tool further along x.
const D1: f64 = 400.0;
const A2: f64 = 450.0;
const A3: f64 = 420.0;
const D6: f64 = 90.0;

fn arm6() -> Chain {
    let lim = Some((-PI * 0.95, PI * 0.95));
    Chain {
        joints: vec![
            joint("base", [0.0; 3], [0.0, 0.0, 1.0], lim),
            joint("shoulder", [0.0, 0.0, D1], [0.0, 1.0, 0.0], lim),
            joint("elbow", [A2, 0.0, 0.0], [0.0, 1.0, 0.0], lim),
            joint("roll", [A3, 0.0, 0.0], [1.0, 0.0, 0.0], lim),
            joint("pitch", [0.0; 3], [0.0, 1.0, 0.0], lim),
            joint("roll2", [0.0; 3], [1.0, 0.0, 0.0], lim),
        ],
        tool: at(D6, 0.0, 0.0),
    }
}

/// The arm's closed form for its first three angles (the elbow branch given): the wrist centre
/// from the pose, the base's yaw to it, a 2R in the vertical plane (a turn about +y lowers +x).
fn arm6_closed(pose: &Frame, elbow_sign: f64) -> [f64; 3] {
    let x = pose.x().get();
    let c = pose.origin - x * D6;
    let t1 = dmath::atan2(c.y, c.x);
    let r = (c.x * c.x + c.y * c.y).sqrt();
    let s = c.z - D1;
    // in the plane: forward r, up s; pitch angles are measured downward
    let c3 = (r * r + s * s - A2 * A2 - A3 * A3) / (2.0 * A2 * A3);
    let t3 = elbow_sign * dmath::acos(c3.clamp(-1.0, 1.0));
    let up = dmath::atan2(s, r);
    let t2 = -(up + dmath::atan2(A3 * dmath::sin(t3), A2 + A3 * dmath::cos(t3)));
    [t1, t2, t3]
}

#[test]
fn a_6r_arm_meets_its_closed_form_and_its_pose() {
    let c = arm6();
    let truths = [
        [0.3, -0.4, 0.9, 0.2, -0.6, 0.4],
        [-1.2, 0.2, 0.5, -0.8, 0.9, -0.3],
        [2.0, -0.9, 1.4, 1.1, 0.4, 2.2],
    ];
    for q in truths {
        let pose = c.tool_at(&q);
        // the oracle agrees with the arm it describes (one of its elbows is q's)
        let a = arm6_closed(&pose, 1.0);
        let b = arm6_closed(&pose, -1.0);
        let near = |w: [f64; 3]| (0..3).all(|i| wrap(w[i] - q[i]).abs() < 1e-6);
        assert!(near(a) || near(b), "closed form {a:?} / {b:?} vs {q:?}");
        let want = if near(a) { a } else { b };
        let start: Vec<f64> = q.iter().map(|v| v + 0.15).collect();
        let s = c.solve(
            &Target {
                pos: pose.origin,
                rot: Some(pose),
            },
            &start,
            tight(),
        );
        assert!(s.reachable, "{:?}", s.reason);
        assert!(
            s.pos_err < 1e-6 && s.rot_err < 1e-8,
            "{} {}",
            s.pos_err,
            s.rot_err
        );
        for i in 0..3 {
            assert!(
                wrap(s.q[i] - want[i]).abs() < 1e-6,
                "arm joint {i}: {:?} vs {want:?}",
                s.q
            );
        }
        // and the whole pose is the target's
        let got = c.tool_at(&s.q);
        assert!((got.origin - pose.origin).length() < 1e-6);
        for (u, v) in [(got.x(), pose.x()), (got.y(), pose.y()), (got.z(), pose.z())] {
            assert!((u.get() - v.get()).length() < 1e-8);
        }
        assert_eq!(s.redundancy, 0);
        assert!(s.sigma_min > 0.0 && s.manipulability > 0.0);
    }
}

#[test]
fn a_redundant_arm_uses_its_null_space_within_limits() {
    // the 6R with one more roll in the forearm: 7 variables, 6 rows
    let mut c = arm6();
    c.joints.insert(
        3,
        joint(
            "forearm",
            [A3 * 0.5, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            Some((-0.5, 0.5)),
        ),
    );
    c.joints[4].origin = at(A3 * 0.5, 0.0, 0.0);
    let q = [0.3, -0.4, 0.9, 0.1, 0.2, -0.6, 0.4];
    let pose = c.tool_at(&q);
    let s = c.solve(
        &Target {
            pos: pose.origin,
            rot: Some(pose),
        },
        &[0.0; 7],
        tight(),
    );
    assert!(s.reachable, "{:?}", s.reason);
    assert_eq!(s.redundancy, 1);
    for (j, v) in c.joints.iter().zip(&s.q) {
        let (lo, hi) = j.limit.unwrap();
        assert!((lo..=hi).contains(v), "{} at {v}", j.name);
    }
    let got = c.tool_at(&s.q);
    assert!((got.origin - pose.origin).length() < 1e-6);
}

#[test]
fn out_of_reach_says_how_far() {
    let s = planar2().solve(
        &Target {
            pos: Point3::new(600.0, 0.0, 0.0),
            rot: None,
        },
        &[0.0, 0.3],
        tight(),
    );
    assert!(!s.reachable);
    match s.reason {
        Some(Reason::OutOfReach { distance, reach }) => {
            assert!((distance - 600.0).abs() < 1e-9);
            assert!((reach - 500.0).abs() < 1e-9);
        }
        r => panic!("{r:?}"),
    }
    // the nearest it got: the arm straight toward it
    assert!((s.pos_err - 100.0).abs() < 1e-3, "{}", s.pos_err);
}

#[test]
fn a_limit_in_the_way_is_named() {
    let mut c = planar2();
    c.joints[1].limit = Some((0.0, 0.1));
    // needs an elbow of about 1.4 rad either way: past the limit
    let s = c.solve(
        &Target {
            pos: Point3::new(250.0, 150.0, 0.0),
            rot: None,
        },
        &[0.0, 0.0],
        tight(),
    );
    assert!(!s.reachable);
    assert_eq!(
        s.reason.as_ref().map(Reason::kind),
        Some("JointLimits"),
        "{:?}",
        s.reason
    );
    assert_eq!(s.at_limits, vec!["elbow".to_string()]);
}

#[test]
fn coaxial_joints_are_singular() {
    // two joints on one axis: the tool only goes round a circle of 100
    let c = Chain {
        joints: vec![
            joint("a", [0.0; 3], [0.0, 0.0, 1.0], None),
            joint("b", [0.0; 3], [0.0, 0.0, 1.0], None),
        ],
        tool: at(100.0, 0.0, 0.0),
    };
    let s = c.solve(
        &Target {
            pos: Point3::new(50.0, 0.0, 0.0),
            rot: None,
        },
        &[0.0, 0.0],
        tight(),
    );
    assert!(!s.reachable);
    match &s.reason {
        Some(Reason::Singular { joints, .. }) => assert_eq!(joints, &["a".to_string(), "b".to_string()]),
        r => panic!("{r:?}"),
    }
}

#[test]
fn a_straight_arm_at_full_reach_is_reached_with_no_blow_up() {
    // the boundary of the workspace: singular, yet the damped step lands on it
    let s = planar2().solve(
        &Target {
            pos: Point3::new(500.0, 0.0, 0.0),
            rot: None,
        },
        &[0.2, 0.4],
        tight(),
    );
    assert!(s.pos_err < 0.5, "{}", s.pos_err);
    assert!(s.q.iter().all(|v| v.is_finite()));
    assert!(s.sigma_min < 1e-2 * s.sigma_max);
}

#[test]
fn a_prismatic_and_a_mimic_join_the_chain() {
    // a slide along x (metres), then a turn, with a second turn following the first at half
    let mut j0 = joint("slide", [0.0; 3], [1.0, 0.0, 0.0], Some((0.0, 0.5)));
    j0.kind = JointKind::Prismatic;
    let mut follow = joint("follow", [100.0, 0.0, 0.0], [0.0, 0.0, 1.0], None);
    follow.mimic = Some((1, 0.5, 0.0));
    let c = Chain {
        joints: vec![j0, joint("turn", [0.0; 3], [0.0, 0.0, 1.0], None), follow],
        tool: at(50.0, 0.0, 0.0),
    };
    assert_eq!(c.variables(), vec![0, 1]);
    let q = c.expand(&[0.2, 0.6]);
    assert_eq!(q, vec![0.2, 0.6, 0.3]);
    let pose = c.tool_at(&q);
    let s = c.solve(
        &Target {
            pos: pose.origin,
            rot: None,
        },
        &[0.1, 0.5, 0.0],
        tight(),
    );
    assert!(s.reachable, "{:?}", s.reason);
    assert!((c.tool_at(&s.q).origin - pose.origin).length() < 1e-6);
    assert!((s.q[2] - 0.5 * s.q[1]).abs() < 1e-12, "the mimic follows");
}

#[test]
fn the_same_answer_every_run() {
    let c = arm6();
    let pose = c.tool_at(&[0.5, -0.3, 0.8, 0.1, 0.7, -0.2]);
    let t = Target {
        pos: pose.origin,
        rot: Some(pose),
    };
    let a = c.solve(&t, &[0.0; 6], tight());
    let b = c.solve(&t, &[0.0; 6], tight());
    assert_eq!(a, b);
    // native = wasm: the answer's bits (dmath only), checked on every target
    let h = a.q.iter().fold(0xcbf29ce484222325u64, |h, v| {
        (h ^ v.to_bits()).wrapping_mul(0x100000001b3)
    });
    assert_eq!(h, GOLDEN, "{h:#x}");
}

const GOLDEN: u64 = 0x15d8e3d548c05ec0;

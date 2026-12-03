//! A part turned by a rotation that is not a quarter turn (an indexed setup, 3+2): its faces are
//! moved in floating point and their mu grown by the turn's eps (pose::grow, pose::turn_faces),
//! so a clearance proven against the computed face holds against the true one
//! (verify/forge-cam Rotated.lean). The eps is honoured, not hidden: a ball exactly the clearance
//! c above the turned face is not proven clear of it by c; 2 eps more is.
use forge_cam::pose::{self, Turn};
use forge_cam_geom::check::{Face, Move, Surf, Verdict, certify};
use forge_cam_geom::ival::Ival;
use forge_cam_geom::tool::{Cutter, assemble};

fn ball() -> forge_cam_geom::tool::Body {
    assemble(&Cutter::Ball { d: 6.0 }, 20.0, 6.0, 30.0, None)
        .unwrap()
        .bodies[0]
        .clone()
}

#[test]
fn a_clearance_of_exactly_c_is_refused_and_c_plus_two_eps_passes() {
    // the plane z = 0 over ±50, turned 30° about z: still z = 0, its u and v rounded
    let plane = Face::new(
        Surf::Plane {
            o: [0.0, 0.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 1.0, 0.0],
        },
        Ival::new(-50.0, 50.0),
        Ival::new(-50.0, 50.0),
        None,
        0.0,
        0,
    );
    let t = Turn::about_z(30.0);
    let turned = pose::turn_faces(std::slice::from_ref(&plane), &t).unwrap();
    let f = &turned[0];
    let eps = f.mu;
    assert!(eps > 0.0 && eps < 1e-9, "{eps}");
    let c = 0.5;
    // the ball's tip h above the plane, along a short line
    let at = |h: f64| Move::Line {
        a: [-5.0, 1.0, h],
        b: [5.0, 2.0, h],
    };
    let v = |h: f64| certify(&ball(), f, &at(h), c, 0.001, 200_000).0;
    assert!(
        !matches!(v(c), Verdict::Clear { .. }),
        "exactly c is not proven c clear"
    );
    assert!(matches!(v(c + 2.0 * eps), Verdict::Clear { .. }), "c + 2 eps is");
    // the face as given (no turn) at exactly c: clear (the refusal above is the eps's)
    assert!(matches!(
        certify(&ball(), &plane, &at(c), c, 0.001, 200_000).0,
        Verdict::Clear { .. }
    ));
}

#[test]
fn snapping_a_near_axis_direction_grows_mu_by_what_it_moves() {
    // a cylinder whose axis is z but for 1e-16 in x: snapped to z exactly, its mu
    // grown by at least the change times the most the axis is scaled by (|q| ≤ 10)
    let mut fs = vec![Face::new(
        Surf::Cyl {
            o: [0.0, 0.0, 0.0],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            ax: [1e-16, 0.0, 1.0],
            r: 3.0,
        },
        Ival::new(-1.0, 1.0),
        Ival::new(0.0, 10.0),
        None,
        0.0,
        0,
    )];
    pose::snap(&mut fs);
    match fs[0].surf {
        Surf::Cyl { ax, .. } => assert_eq!(ax, [0.0, 0.0, 1.0]),
        _ => panic!(),
    }
    assert!(fs[0].mu >= 1e-15, "{}", fs[0].mu);
}

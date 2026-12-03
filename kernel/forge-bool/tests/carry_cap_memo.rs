//! A search cut short past its op's cap (a carry onto a spline rim, `forge_geom::intcurve::CARRIED`)
//! is not remembered, for any pair: two cones the algebra leaves to the tracer included. Else a
//! later search on the thread takes the truncated answer (NotAnalytic) and a boolean main answers
//! refuses (the second independent review of PR #75).
// (threads: native only; under WASI there are none)
#![cfg(not(target_os = "wasi"))]
use forge_bool::ssi::searched;
use forge_geom::{Cone, Surface};
use forge_math::{Box3, Frame, Point3, UnitVec3, Vec3};

fn cold(a: &Surface, b: &Surface, r: Box3) -> String {
    let (a, b) = (a.clone(), b.clone());
    std::thread::spawn(move || format!("{:?}", searched(&a, &b, r)))
        .join()
        .unwrap()
}

#[test]
fn a_search_cut_short_past_a_cap_is_not_remembered() {
    let mut cut = 0;
    for (i, ang) in [0.3f64, 0.5, 0.7, 0.9].iter().enumerate() {
        for (j, tilt) in [0.6f64, 1.0, 1.4, std::f64::consts::FRAC_PI_2].iter().enumerate() {
            let a = Surface::Cone(Cone::new(Frame::WORLD, 3.0, *ang).unwrap());
            let dir = Vec3::new(forge_math::dmath::sin(*tilt), 0.0, forge_math::dmath::cos(*tilt))
                .normalize()
                .unwrap()
                .get();
            let b = Surface::Cone(
                Cone::new(
                    Frame::from_z(Point3::new(0.5, 0.3, 1.0), UnitVec3::new_unchecked(dir)),
                    2.0,
                    *ang,
                )
                .unwrap(),
            );
            let r = Box3::from_point(Point3::ORIGIN).grow(8.0 + i as f64 + 0.1 * j as f64);
            let fresh = cold(&a, &b, r);
            // a thread of its own, nothing remembered there yet: the search inside an op past its
            // cap, then one after it
            let (inside, after) = std::thread::spawn(move || {
                let (inside, _) = forge_geom::budget::op(true, || {
                    assert!(forge_geom::budget::cap_op(10));
                    forge_geom::budget::charge(11);
                    format!("{:?}", searched(&a, &b, r))
                });
                (inside, format!("{:?}", searched(&a, &b, r)))
            })
            .join()
            .unwrap();
            cut += (inside != fresh) as usize;
            assert_eq!(after, fresh, "half-angle {ang}, tilt {tilt}");
        }
    }
    // (the test asks something only where the cap cut a search short)
    assert!(cut > 0);
}

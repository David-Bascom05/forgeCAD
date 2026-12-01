//! Patches (`check::Patch`, research/cam/gaps-plan.md 1c): a surface known only by enclosures
//! (and, where it has one, a distance lower bound from a 1-Lipschitz implicit). A plane and a
//! sphere given as patches, against a ball cutter's moves: a move clear of the surface by more
//! than the tolerance is proven clear, by the capsule's Lipschitz cells (`dist_lower`) and by the
//! branch and bound on enclosures alone; a move 0.05 mm into it is never called clear, by either.
use forge_cam_geom::check::{Face, Move, Patch, PatchRef, Verdict, certify};
use forge_cam_geom::ival::Ival;
use forge_cam_geom::tool::{Cutter, assemble};
use std::sync::Arc;

/// z = 0 over p, q (x = p, y = q). `implicit`: z itself (1-Lipschitz, zero on the plane).
#[derive(Debug)]
struct Plane {
    lipschitz: bool,
}

impl Patch for Plane {
    fn kind(&self) -> &'static str {
        "plane"
    }
    fn enclose(&self, p: Ival, q: Ival) -> [Ival; 3] {
        [p, q, Ival::pt(0.0)]
    }
    fn point(&self, p: f64, q: f64) -> [f64; 3] {
        [p, q, 0.0]
    }
    fn digest(&self) -> u64 {
        1
    }
    fn dist_lower(&self, x: [f64; 3]) -> Option<f64> {
        self.lipschitz.then_some(x[2].abs())
    }
}

/// The sphere of radius 10 about the origin, by longitude p and latitude q (radians); its
/// enclosure by the ranges of cos and sin over the boxes, widened. `implicit`: |x| − 10.
#[derive(Debug)]
struct Sphere {
    lipschitz: bool,
}

fn cos_sin(t: Ival) -> (Ival, Ival) {
    // over a box of at most a quarter turn: the ends and any crossing of a multiple of π/2
    let mut c = [forge_math::dmath::cos(t.lo), forge_math::dmath::cos(t.hi)];
    let mut s = [forge_math::dmath::sin(t.lo), forge_math::dmath::sin(t.hi)];
    let h = std::f64::consts::FRAC_PI_2;
    let mut k = (t.lo / h).ceil() as i64;
    while (k as f64) * h <= t.hi {
        let (sk, ck) = match k.rem_euclid(4) {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
        c = [c[0].min(ck), c[1].max(ck)];
        s = [s[0].min(sk), s[1].max(sk)];
        k += 1;
    }
    let w = |a: f64, b: f64| Ival::new(a.min(b) - 1e-12, a.max(b) + 1e-12);
    (w(c[0], c[1]), w(s[0], s[1]))
}

impl Patch for Sphere {
    fn kind(&self) -> &'static str {
        "sphere"
    }
    fn enclose(&self, p: Ival, q: Ival) -> [Ival; 3] {
        let (cp, sp) = cos_sin(p);
        let (cq, sq) = cos_sin(q);
        let r = Ival::pt(10.0);
        [r.mul(cq).mul(cp), r.mul(cq).mul(sp), r.mul(sq)]
    }
    fn point(&self, p: f64, q: f64) -> [f64; 3] {
        let (sp, cp) = forge_math::dmath::sin_cos(p);
        let (sq, cq) = forge_math::dmath::sin_cos(q);
        [10.0 * cq * cp, 10.0 * cq * sp, 10.0 * sq]
    }
    fn digest(&self) -> u64 {
        2
    }
    fn dist_lower(&self, x: [f64; 3]) -> Option<f64> {
        let n = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
        // the root rounds: a few ulps of the size off, toward smaller
        self.lipschitz.then(|| ((n - 10.0).abs() - 1e-12).max(0.0))
    }
}

fn ball() -> forge_cam_geom::tool::Body {
    let c = Cutter::Ball { d: 6.0 };
    assemble(&c, 20.0, 6.0, 30.0, None).unwrap().bodies[0].clone()
}

fn verdict(f: &Face, mv: &Move) -> Verdict {
    certify(&ball(), f, mv, -0.01, 0.001, 200_000).0
}

fn faces(lipschitz: bool) -> (Face, Face) {
    let plane = Face::new_patch(
        PatchRef::new(Arc::new(Plane { lipschitz })),
        Ival::new(-50.0, 50.0),
        Ival::new(-50.0, 50.0),
        1e-5,
        0,
    );
    // the sphere's upper cap (latitude 45° to 90°), longitude a quarter turn at a time
    let sphere = Face::new_patch(
        PatchRef::new(Arc::new(Sphere { lipschitz })),
        Ival::new(-0.75, 0.75),
        Ival::new(0.785, std::f64::consts::FRAC_PI_2),
        1e-5,
        1,
    );
    (plane, sphere)
}

#[test]
fn a_ball_just_clear_of_a_patch_is_proven_clear_and_into_it_never() {
    for lipschitz in [true, false] {
        let (plane, sphere) = faces(lipschitz);
        // over the plane: the tip 0.002 above it, then 0.05 into it
        let over = |z: f64| Move::Line {
            a: [-5.0, 1.0, z],
            b: [5.0, 2.0, z],
        };
        assert!(
            matches!(verdict(&plane, &over(0.002)), Verdict::Clear { .. }),
            "plane, clear, lipschitz {lipschitz}"
        );
        assert!(
            !matches!(verdict(&plane, &over(-0.05)), Verdict::Clear { .. }),
            "plane, into it, lipschitz {lipschitz}"
        );
        // across the sphere's top: the ball's centre 13 + h from the sphere's centre along a
        // short line over the pole (the tip at 10 + h above it there)
        let top = |h: f64| Move::Line {
            a: [-0.5, 0.0, 10.0 + h],
            b: [0.5, 0.0, 10.0 + h],
        };
        // the line's ends are off the pole: the ball's distance there is √(0.25 + (13 + h)²) − 13
        assert!(
            matches!(verdict(&sphere, &top(0.002)), Verdict::Clear { .. }),
            "sphere, clear, lipschitz {lipschitz}"
        );
        assert!(
            !matches!(verdict(&sphere, &top(-0.05)), Verdict::Clear { .. }),
            "sphere, into it, lipschitz {lipschitz}"
        );
    }
}

#[test]
fn a_patch_face_evaluates_by_its_enclosure_and_keys_by_its_digest() {
    let (plane, _) = faces(true);
    let b = plane.eval(Ival::new(1.0, 2.0), Ival::new(-3.0, -1.0));
    assert_eq!(b, [Ival::new(1.0, 2.0), Ival::new(-3.0, -1.0), Ival::pt(0.0)]);
    assert_eq!(
        plane.bbox,
        [Ival::new(-50.0, 50.0), Ival::new(-50.0, 50.0), Ival::pt(0.0)]
    );
    assert_eq!(
        format!("{:?}", plane.patch.as_ref().unwrap()),
        "Patch(plane, 0000000000000001)"
    );
}

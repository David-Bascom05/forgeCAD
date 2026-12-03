//! A thin spike is not a slit (independent review of #76): a valid prism with a spike 20 mm long
//! and 0.04 mm wide, written stating an uncertainty above the spike's width, reads whole, its
//! volume the file's, verified.
use forge_math::{Frame, Point2};
use forge_ops::profile::{ProfileLoop, Segment};
use forge_ops::{Profile, extrude};
use forge_step::{Limits, Options, export, import};

fn poly(pts: &[(f64, f64)]) -> ProfileLoop {
    let n = pts.len();
    ProfileLoop::new(
        (0..n)
            .map(|i| {
                (
                    Segment::Line {
                        a: Point2::new(pts[i].0, pts[i].1),
                        b: Point2::new(pts[(i + 1) % n].0, pts[(i + 1) % n].1),
                    },
                    i as u64,
                )
            })
            .collect(),
    )
}

#[test]
fn a_spike_narrower_than_the_uncertainty_is_kept() {
    let pts = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 1.0),
        (30.0, 1.02),
        (12.0, 1.04),
        (0.0, 1.04),
    ];
    let p = Profile {
        plane: Frame::WORLD,
        loops: vec![poly(&pts)],
    };
    let body = extrude(&p, 2.0, 1).unwrap();
    let want = p.area() * 2.0;
    for tol in [1e-3, 0.01, 0.05] {
        let o = Options {
            tol,
            ..Options::default()
        };
        let text = export(&body, &o).unwrap().text;
        let got = import(text.as_bytes(), &Limits::default()).expect("reads");
        assert!(got.refusals.is_empty(), "tol {tol}: {:?}", got.refusals);
        assert_eq!(got.solids.len(), 1);
        let s = &got.solids[0];
        assert_eq!(s.body.faces.len(), 8, "tol {tol}");
        let v = s.mass.as_ref().expect("measured").volume;
        assert!((v - want).abs() < 1e-6 * want, "tol {tol}: volume {v} vs {want}");
        assert!(s.body.unverified.is_none(), "tol {tol}: {:?}", s.body.unverified);
    }
}

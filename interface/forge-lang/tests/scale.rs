//! `scale(of: BODIES, by: k | (kx, ky, kz), about: P)`: bodies scaled as a whole, uniformly or
//! along the part's axes, each face kept its kind and its name. Measured against exact volumes;
//! a stretch that cannot keep a face's kind is refused, typed, saying which.

use forge_lang::error::Error;
use forge_lang::{Options, Run};
use std::f64::consts::PI;

fn run(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

fn ok(src: &str) -> Run {
    let r = run(src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, src));
    let m = r.measure.as_ref().expect("measured");
    assert_eq!(m.problems, 0, "{}", forge_lang::report::text(&r, src));
    r
}

fn volume(r: &Run) -> f64 {
    r.measure.as_ref().unwrap().volume
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} vs {b}");
}

/// A 10 × 20 × 30 block with a hole of radius 3 through it along z.
const BLOCK: &str = "sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (10, 20))
  h = circle((5, 10), 3)
}
base = extrude(plan, 30)
";

fn block_volume() -> f64 {
    (200.0 - PI * 9.0) * 30.0
}

#[test]
fn a_uniform_scale_scales_volume_by_its_cube() {
    let r = ok(&format!("{BLOCK}big = scale(of: base, by: 2)\n"));
    close(volume(&r), block_volume() * 8.0);
    let r = ok(&format!(
        "{BLOCK}small = scale(of: base, by: 0.5, about: (5, 10, 15))\n"
    ));
    close(volume(&r), block_volume() / 8.0);
}

#[test]
fn a_stretch_along_the_holes_axis_keeps_it_round() {
    // z three times: the hole stays a cylinder of radius 3
    let r = ok(&format!("{BLOCK}tall = scale(of: base, by: (1, 1, 3))\n"));
    close(volume(&r), block_volume() * 3.0);
    // across it evenly: the hole's radius doubles with x and y
    let r = ok(&format!("{BLOCK}wide = scale(of: base, by: (2, 2, 1))\n"));
    close(volume(&r), block_volume() * 4.0);
}

#[test]
fn a_stretch_that_would_squash_the_hole_is_refused_saying_so() {
    let src = format!("{BLOCK}squash = scale(of: base, by: (2, 1, 1))\n");
    let r = run(&src);
    let kinds: Vec<_> = r.errors.iter().map(Error::kind).collect();
    assert_eq!(kinds, ["Build"], "{}", forge_lang::report::text(&r, &src));
    let text = forge_lang::report::text(&r, &src);
    assert!(text.contains("round"), "{text}");
    // a plain block stretches any way
    let plain = "sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (10, 20))
}
base = extrude(plan, 30)
s = scale(of: base, by: (2, 0.5, 3))
";
    close(volume(&ok(plain)), 6000.0 * 3.0);
}

#[test]
fn later_features_find_the_scaled_faces_by_their_names() {
    let src = format!(
        "{BLOCK}big = scale(of: base, by: 2)\nround = fillet(edges(between: (base.end, base.side(plan.o[0]))), 1)\n"
    );
    let r = ok(&src);
    assert!(volume(&r) < block_volume() * 8.0);
}

#[test]
fn a_factor_must_be_more_than_nothing() {
    for by in ["0", "-2", "(1, 0, 1)"] {
        let src = format!("{BLOCK}s = scale(of: base, by: {by})\n");
        let kinds: Vec<_> = run(&src).errors.iter().map(Error::kind).collect();
        assert_eq!(kinds, ["BadValue"], "{by}");
    }
}

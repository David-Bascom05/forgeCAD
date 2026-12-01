//! `construction: true` on every sketch curve kind: the curve is solved with the rest (its
//! constraints hold, other geometry can lean on it) but it is no side of any region. Each kind is
//! drawn crossing a 40 × 20 plate's outline: as real geometry that crossing is `SketchProfile`;
//! as construction the plate extrudes to exactly its own volume.

use forge_lang::error::Error;
use forge_lang::{Options, Run};

fn run(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

fn part(extra: &str) -> String {
    format!(
        "sketch s(on: xy) {{
  o = rect(corner: (0, 0), size: (40, 20))
  {extra}
}}
base = extrude(s, 5)
"
    )
}

/// Each kind, crossing the plate's outline; `{c}` takes the flag.
const KINDS: [&str; 10] = [
    "k = line((-5, 10), (45, 10){c})",
    "k = arc(center: (40, 10), from: (40, 0), to: (40, 20){c})",
    "k = circle((0, 10), 6{c})",
    "k = ellipse(center: (20, 20), major: (30, 20), b: 4{c})",
    "k = earc(center: (20, 0), major: (30, 0), b: 4, from: (30, 0), to: (10, 0){c})",
    "k = rect(center: (40, 20), size: (10, 10){c})",
    "k = slot((-5, 10), (5, 10), 2{c})",
    "k = hull((-5, 5), (5, 5), (5, 15){c})",
    "k = poly([(35, 15), (45, 15), (45, 25)]{c})",
    "k = spline([(-5, 5), (20, 10), (45, 5)]{c})",
];

#[test]
fn every_kind_crossing_the_outline_is_a_profile_error_as_real_geometry() {
    for k in KINDS {
        let src = part(&k.replace("{c}", ""));
        let r = run(&src);
        let kinds: Vec<_> = r.errors.iter().map(Error::kind).collect();
        assert!(
            kinds.contains(&"SketchProfile"),
            "{k}: {kinds:?}\n{}",
            forge_lang::report::text(&r, &src)
        );
    }
}

#[test]
fn every_kind_marked_construction_leaves_the_plate_as_it_was() {
    let plain = run(&part(""));
    assert!(plain.errors.is_empty());
    let want = plain.measure.as_ref().expect("measured").volume;
    assert!((want - 4000.0).abs() < 1e-6, "{want}");
    for k in KINDS {
        let src = part(&k.replace("{c}", ", construction: true"));
        let r = run(&src);
        assert!(r.errors.is_empty(), "{k}\n{}", forge_lang::report::text(&r, &src));
        let got = r.measure.as_ref().expect("measured").volume;
        assert_eq!(got.to_bits(), want.to_bits(), "{k}: {got} vs {want}");
    }
}

#[test]
fn a_path_block_marked_construction_makes_no_region() {
    let src = part(
        "path k(start: (-5, 5), construction: true) {
    line(to: (45, 5))
    line(to: (45, 15))
    close()
  }",
    );
    let r = run(&src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, &src));
    assert!((r.measure.as_ref().unwrap().volume - 4000.0).abs() < 1e-6);
}

#[test]
fn construction_geometry_still_drives_what_is_tied_to_it() {
    // a hole's centre held on a construction circle's centre: the circle places it, the plate
    // keeps only the hole
    let src = "sketch s(on: xy) {
  o = rect(corner: (0, 0), size: (40, 20))
  g = circle((20, 10), 30, construction: true)
  h = circle(near(3, 3), 4)
  concentric(h, g)
}
base = extrude(s, 5)
";
    let r = run(src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, src));
    let v = r.measure.as_ref().unwrap().volume;
    let hole = std::f64::consts::PI * 16.0 * 5.0;
    assert!((v - (4000.0 - hole)).abs() < 1e-3, "{v}");
}

#[test]
fn construction_takes_only_a_bool() {
    let src = part("k = circle((0, 10), 6, construction: 1)");
    let r = run(&src);
    let kinds: Vec<_> = r.errors.iter().map(Error::kind).collect();
    assert_eq!(kinds, ["WrongType"], "{}", forge_lang::report::text(&r, &src));
    let src = part("k = hull((-5, 5), (5, 5), (5, 15), construction: \"yes\")");
    let kinds: Vec<_> = run(&src).errors.iter().map(Error::kind).collect();
    assert_eq!(kinds, ["WrongType"]);
}

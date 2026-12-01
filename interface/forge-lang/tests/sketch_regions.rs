//! `S.region(at: (x, y))`: a region of a sketch whose curves cross, picked by a point inside it.
//! A 40 × 20 plate's outline and a circle of 8 about its right side's middle cross; `extrude(S)`
//! refuses that (`SketchProfile`), the regions by a point each build, and their faces keep the
//! curves' names.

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

const SKETCH: &str = "sketch s(on: xy) {
  o = rect(corner: (0, 0), size: (40, 20))
  c = circle((40, 10), 8)
}
";

const HALF: f64 = PI * 64.0 / 2.0;

#[test]
fn the_whole_sketch_still_refuses_crossing_curves() {
    let src = format!("{SKETCH}base = extrude(s, 5)\n");
    let kinds: Vec<_> = run(&src).errors.iter().map(Error::kind).collect();
    assert_eq!(kinds, ["SketchProfile"]);
}

#[test]
fn each_region_by_a_point_inside_it() {
    // the plate less the bite the circle takes
    let r = ok(&format!("{SKETCH}base = extrude(s.region(at: (10, 10)), 5)\n"));
    assert!((volume(&r) - (800.0 - HALF) * 5.0).abs() < 1e-6, "{}", volume(&r));
    // the half-disc outside the plate
    let r = ok(&format!("{SKETCH}base = extrude(s.region(at: (45, 10)), 5)\n"));
    assert!((volume(&r) - HALF * 5.0).abs() < 1e-6, "{}", volume(&r));
    // the two inner pieces joined again make the plate
    let r = ok(&format!(
        "{SKETCH}base = extrude(s.region(at: (10, 10)), 5)\nbite = extrude(s.region(at: (37, 10)), 5)\n"
    ));
    assert!((volume(&r) - 4000.0).abs() < 1e-6, "{}", volume(&r));
}

#[test]
fn a_region_cuts_and_its_cut_curves_name_every_piece_of_wall() {
    // a cut through the plate by the outer half-disc's region, on a plate of its own
    let src = "sketch plan(on: xy) {
  plate = rect(corner: (0, -20), size: (80, 60))
}
base = extrude(plan, 5)
sketch s(on: base.end) {
  o = rect(corner: (0, 0), size: (40, 20))
  c = circle((40, 10), 8)
}
pocket = cut(s.region(at: (10, 10)), 2)
";
    let r = ok(src);
    let want = 80.0 * 60.0 * 5.0 - (800.0 - HALF) * 2.0;
    assert!((volume(&r) - want).abs() < 1e-6, "{}", volume(&r));
    // the circle's piece on the pocket's wall, and the rectangle's sides cut by it: every piece
    // a face of its own, all found by the curve's name
    let asks = ["pocket.side(s.c)", "pocket.side(s.o[1])", "pocket.side(s.o[0])"];
    let opts = Options {
        asks: asks.iter().map(|s| s.to_string()).collect(),
        ..Options::default()
    };
    let r = forge_lang::run(src, opts, Default::default()).0;
    let faces = |k: usize| match &r.asked[k].1 {
        forge_lang::anchors::Asked::Faces(f, _) => f.len(),
        o => panic!("{}: {o:?}", asks[k]),
    };
    // the arc inside the plate (its wall as the kernel splits it); the right side's two pieces
    // either side of the bite, both found by the side's name; the bottom, whole
    assert!(faces(0) >= 1);
    assert_eq!((faces(1), faces(2)), (2, 1));
}

#[test]
fn a_point_in_no_region_is_said_where_it_is_written() {
    let src = format!("{SKETCH}base = extrude(s.region(at: (-5, 10)), 5)\n");
    let r = run(&src);
    let kinds: Vec<_> = r.errors.iter().map(Error::kind).collect();
    assert_eq!(kinds, ["SketchRegion"], "{}", forge_lang::report::text(&r, &src));
    let text = forge_lang::report::text(&r, &src);
    assert!(text.contains("(-5, 10) lies in no closed region"), "{text}");
    let at = src.find("(-5, 10)").unwrap() as u32;
    assert_eq!(r.errors[0].span().unwrap().lo, at);
}

#[test]
fn construction_takes_no_part_in_the_regions() {
    let src = "sketch s(on: xy) {
  o = rect(corner: (0, 0), size: (40, 20))
  c = circle((40, 10), 8, construction: true)
}
base = extrude(s.region(at: (10, 10)), 5)
";
    let r = ok(src);
    assert!((volume(&r) - 4000.0).abs() < 1e-6);
}

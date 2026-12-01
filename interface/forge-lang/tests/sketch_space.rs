//! `sketch NAME(on: space)`: points, lines and arcs in the part's frame, held by constraints in
//! three dimensions, and a sweep along them. A pipe run leaves the plane it starts in: along x,
//! a bend of radius 10 up into z, then up z; its volume is the two straight cylinders and the
//! quarter torus between them, exactly.

use forge_lang::error::Error;
use forge_lang::{Options, Run};
use std::f64::consts::PI;

fn run(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

const RUN: &str = "shared r = 3
shared leg1 = 90
shared leg2 = 50
shared bend_r = 10
sketch sec(on: yz) {
  c = circle((0, 0), r)
}
sketch pipe_run(on: space) {
  a = pt3(0, 0, 0)
  b = near3(88, 1, 0)
  o = near3(90, 0, 9)
  d = near3(99, 0, 11)
  e = near3(101, 0, 58)
  l1 = line(a, b)
  bend = arc(center: o, from: b, to: d, normal: (0, -1, 0))
  l2 = line(d, e)
  along(l1, X)
  along(l2, Z)
  on(o, xz)
  tangent(l1, bend)
  tangent(l2, bend)
  distance(l1, leg1)
  distance(l2, leg2)
  distance(b, o, bend_r)
}
";

#[test]
fn a_run_out_of_its_starting_plane_solves_and_sweeps_exactly() {
    let src = format!("{RUN}pipe = sweep(sec.c, along: [pipe_run.l1, pipe_run.bend, pipe_run.l2])\n");
    let r = run(&src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, &src));
    assert!(
        !r.warnings
            .iter()
            .any(|w| format!("{w:?}").contains("UnderConstrained")),
        "fully held: {:?}",
        r.warnings
    );
    assert!(
        !r.warnings
            .iter()
            .any(|w| format!("{w:?}").contains("WorldAfterFirst")),
        "the part's planes and axes are a space sketch's own: {:?}",
        r.warnings
    );
    let m = r.measure.as_ref().expect("measured");
    assert_eq!(m.problems, 0, "{}", forge_lang::report::text(&r, &src));
    let want = PI * 9.0 * (140.0 + PI / 2.0 * 10.0);
    assert!((m.volume - want).abs() < 1e-6 * want, "{} vs {want}", m.volume);
}

#[test]
fn a_point_of_the_run_is_a_point_of_the_part() {
    // a hole's place, a work plane's origin: the run's end where it solved
    let opts = Options {
        asks: vec!["pipe_run.e".into(), "pipe_run.bend.center".into()],
        ..Options::default()
    };
    let r = forge_lang::run(RUN, opts, Default::default()).0;
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, RUN));
    let at = |k: usize| match &r.asked[k].1 {
        forge_lang::anchors::Asked::Point(p) => *p,
        o => panic!("{o:?}"),
    };
    assert!(
        at(0).distance(forge_math::Point3::new(100.0, 0.0, 60.0)) < 1e-8,
        "{:?}",
        at(0)
    );
    assert!(
        at(1).distance(forge_math::Point3::new(90.0, 0.0, 10.0)) < 1e-8,
        "{:?}",
        at(1)
    );
}

#[test]
fn freedom_left_is_said_and_a_conflict_is_an_error() {
    let src = "sketch s(on: space) {
  a = pt3(0, 0, 0)
  b = near3(10, 0, 0)
  l = line(a, b)
  along(l, X)
}
";
    let r = run(src);
    assert!(r.errors.is_empty());
    let free = r
        .warnings
        .iter()
        .find_map(|w| {
            format!("{w:?}")
                .contains("UnderConstrained")
                .then(|| format!("{w:?}"))
        })
        .expect("its length is free");
    assert!(free.contains("dof: 1"), "{free}");
    let src = "sketch s(on: space) {
  a = pt3(0, 0, 0)
  b = near3(10, 0, 0)
  l = line(a, b)
  distance(l, 10)
  distance(a, b, 12)
}
";
    let kinds: Vec<_> = run(src).errors.iter().map(Error::kind).collect();
    assert_eq!(kinds, ["SketchNotSolved"]);
}

#[test]
fn its_words_are_its_own_outside_it_names_stay_free() {
    // a part's own `along` and `on`, as parts already have them, stay theirs
    let src = "sketch plan(on: xy) {
  along = line((0, 0), (10, 0), construction: true)
  o = rect(corner: (0, 0), size: (10, 10))
}
on = extrude(plan, 2)
";
    let r = run(src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, src));
}

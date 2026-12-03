//! `sweep(P, along: [..], corners: "miter" | "round")`: a path that turns corners. Mitred, each
//! run is cut at the plane bisecting the corner, so a profile centred on the path keeps its area
//! all along the centre line: the volume is the area times the path's length, exactly. Round, a
//! ball of the profile's radius joins the runs.

use forge_lang::error::Error;
use forge_lang::{Options, Run};
use std::f64::consts::PI;

fn run(src: &str) -> Run {
    forge_lang::run(src, Options::default(), Default::default()).0
}

fn volume(src: &str) -> f64 {
    let r = run(src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, src));
    let m = r.measure.as_ref().expect("measured");
    assert_eq!(m.problems, 0, "{}", forge_lang::report::text(&r, src));
    m.volume
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-7 * b.abs().max(1.0), "{a} vs {b}");
}

/// An L in the xy plane: 50 along x, then 40 along y.
const ELL: &str = "sketch run(on: xy) {
  l1 = line((0, 0), (50, 0))
  l2 = line((50, 0), (50, 40))
}
";

fn square() -> String {
    format!("{ELL}sketch sec(on: yz) {{\n  s = rect(center: (0, 0), size: (4, 4))\n}}\n")
}

fn round() -> String {
    format!("{ELL}sketch sec(on: yz) {{\n  c = circle((0, 0), 3)\n}}\n")
}

#[test]
fn a_mitred_corner_keeps_the_area_along_the_centre_line() {
    let src = format!("{}tube = sweep(sec.s, along: [run.l1, run.l2])\n", square());
    close(volume(&src), 16.0 * 90.0);
    let src = format!(
        "{}tube = sweep(sec.c, along: [run.l1, run.l2], corners: \"miter\")\n",
        round()
    );
    close(volume(&src), PI * 9.0 * 90.0);
}

#[test]
fn a_path_out_of_a_plane_turns_its_profile_with_it() {
    // x, then up z, then along y: two corners about different axes
    let src = "sketch sec(on: yz) {
  s = rect(center: (0, 0), size: (4, 6))
}
sketch r(on: space) {
  a = pt3(0, 0, 0)
  b = pt3(50, 0, 0)
  c = pt3(50, 0, 30)
  d = pt3(50, 40, 30)
  l1 = line(a, b)
  l2 = line(b, c)
  l3 = line(c, d)
}
tube = sweep(sec.s, along: [r.l1, r.l2, r.l3])
";
    close(volume(src), 24.0 * 120.0);
}

#[test]
fn a_round_corner_is_a_ball() {
    let src = format!(
        "{}pipe = sweep(sec.c, along: [run.l1, run.l2], corners: \"round\")\n",
        round()
    );
    // the runs, less the quarter bicylinder both hold, plus the ball's quarter beyond them
    let r: f64 = 3.0;
    close(
        volume(&src),
        PI * r * r * 90.0 - 4.0 * r * r * r / 3.0 + PI * r * r * r / 3.0,
    );
}

#[test]
fn what_a_corner_cannot_take_is_refused() {
    // a square has no ball
    let src = format!(
        "{}tube = sweep(sec.s, along: [run.l1, run.l2], corners: \"round\")\n",
        square()
    );
    let r = run(&src);
    let text = forge_lang::report::text(&r, &src);
    assert_eq!(
        r.errors.iter().map(Error::kind).collect::<Vec<_>>(),
        ["Build"],
        "{text}"
    );
    assert!(text.contains("round corner"), "{text}");
    // turning straight back
    let src = "sketch run(on: xy) {
  l1 = line((0, 0), (50, 0))
  l2 = line((50, 0), (10, 0))
}
sketch sec(on: yz) {
  c = circle((0, 0), 3)
}
tube = sweep(sec.c, along: [run.l1, run.l2])
";
    assert_eq!(
        run(src).errors.iter().map(Error::kind).collect::<Vec<_>>(),
        ["Build"]
    );
    // and a word it does not know
    let src = format!(
        "{}tube = sweep(sec.c, along: [run.l1, run.l2], corners: \"sharp\")\n",
        round()
    );
    assert_eq!(
        run(&src).errors.iter().map(Error::kind).collect::<Vec<_>>(),
        ["UnknownWord"]
    );
}

#[test]
fn an_off_centre_profile_meets_itself_at_the_miter() {
    // 2 × 4, its centre 2 off the path: the walls meet across the miter only if the profile is
    // turned (not mirrored) round the corner; the volume is then the area along the centre line
    // plus or less the offset's share, 2 · area · offset · tan(45deg), by the side it is on
    let src = format!(
        "{ELL}sketch sec(on: yz) {{\n  s = rect(center: (2, 0), size: (2, 4))\n}}\ntube = sweep(sec.s, along: [run.l1, run.l2])\n"
    );
    let v = volume(&src);
    let (a, off) = (8.0, 2.0);
    assert!(
        (v - (a * 90.0 + 2.0 * a * off)).abs() < 1e-7 * v
            || (v - (a * 90.0 - 2.0 * a * off)).abs() < 1e-7 * v,
        "{v}"
    );
}

//! A flat face of the part as a loft's profile (its outer loop, read from the part as it stands),
//! and `tangent: true`: a smooth loft leaving such a face tangent to the faces round it.

use forge_lang::error::Error;
use forge_lang::{Options, Run};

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

fn kinds(src: &str) -> Vec<&'static str> {
    run(src).errors.iter().map(Error::kind).collect()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-7 * b.abs().max(1.0), "{a} vs {b}");
}

/// A 40 × 30 × 10 block, and a 20 × 15 rectangle 20 over its top, centred on it.
const BLOCK: &str = "shared up = 20
sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (40, 30))
}
base = extrude(plan, 10)
sketch top(on: offset(base.end, up)) {
  s = rect(center: (20, 15), size: (20, 15))
}
";

#[test]
fn a_ruled_loft_from_a_face_is_a_prismatoid() {
    // h / 6 (A0 + 4 Am + A1) on the block
    let src = format!("{BLOCK}neck = loft([base.end, top])\n");
    close(
        volume(&src),
        12000.0 + 20.0 / 6.0 * (1200.0 + 4.0 * 30.0 * 22.5 + 300.0),
    );
    // the face is read where the loft stands: a taller block moves it
    let src =
        format!("{BLOCK}neck = loft([base.end, top])\n").replace("extrude(plan, 10)", "extrude(plan, 14)");
    close(
        volume(&src),
        16800.0 + 20.0 / 6.0 * (1200.0 + 4.0 * 30.0 * 22.5 + 300.0),
    );
}

#[test]
fn tangent_to_square_neighbours_is_leaving_the_face_square() {
    let src = "sketch plan(on: xy) {
  c = circle((0, 0), 10)
}
boss = extrude(plan, 10)
sketch tip(on: offset(boss.end, 25)) {
  c = circle((0, 0), 4)
}
";
    let tangent = volume(&format!(
        "{src}neck = loft([boss.end, tip], smooth: true, tangent: true)\n"
    ));
    let square = volume(&format!(
        "{src}neck = loft([boss.end, tip], smooth: true, start: 1)\n"
    ));
    close(tangent, square);
    let free = volume(&format!("{src}neck = loft([boss.end, tip], smooth: true)\n"));
    assert!((tangent - free).abs() > 1.0, "{tangent} {free}");
}

#[test]
fn what_cannot_be_a_profile_is_refused_saying_why() {
    // a chamfered rim: its faces lean off the top
    let src = format!(
        "{BLOCK}edge = chamfer(edges(between: (base.end, base.side(plan.o[0]))), 2)\nneck = loft([base.end, top], smooth: true, tangent: true)\n"
    );
    let r = run(&src);
    assert_eq!(
        r.errors.iter().map(Error::kind).collect::<Vec<_>>(),
        ["FaceProfile"]
    );
    assert!(forge_lang::report::text(&r, &src).contains("leans"));
    // without tangent the chamfered top is still a profile
    let src = src.replace(", smooth: true, tangent: true", "");
    let r = run(&src);
    assert!(r.errors.is_empty(), "{}", forge_lang::report::text(&r, &src));
    // a curved face
    let src = "sketch plan(on: xy) {
  c = circle((0, 0), 10)
}
boss = extrude(plan, 10)
sketch tip(on: offset(boss.end, 25)) {
  c = circle((0, 0), 4)
}
neck = loft([boss.side(plan.c), tip])
";
    assert_eq!(kinds(src), ["FaceProfile"]);
    // tangent on a ruled loft, or with no face at an end
    assert_eq!(
        kinds(&format!("{BLOCK}neck = loft([base.end, top], tangent: true)\n")),
        ["NotWith"]
    );
    let src = format!(
        "{BLOCK}sketch low(on: offset(base.end, 5)) {{\n  s = rect(center: (20, 15), size: (30, 20))\n}}\nneck = loft([low, top], smooth: true, tangent: true)\n"
    );
    assert_eq!(kinds(&src), ["FaceProfile"]);
}

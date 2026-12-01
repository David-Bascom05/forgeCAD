//! `shell(t, open: F, walls: [(FACES, t2), ..])`: walls of their own thickness on some faces, the
//! rest `t`. A 40 × 30 × 20 box opened at its top: its cavity is the box less each wall, so the
//! volume left is exact.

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

fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} vs {b}");
}

const BOX: &str = "sketch plan(on: xy) {
  o = rect(corner: (0, 0), size: (40, 30))
}
box = extrude(plan, 20)
";

fn shelled(walls: &str) -> String {
    format!("{BOX}cup = shell(2, open: box.end{walls})\n")
}

#[test]
fn without_walls_a_shell_is_as_it_was() {
    close(volume(&shelled("")), 24000.0 - 36.0 * 26.0 * 18.0);
    close(volume(&shelled(", walls: []")), 24000.0 - 36.0 * 26.0 * 18.0);
}

#[test]
fn a_thick_floor_and_a_thick_side() {
    // the floor 6: the cavity 14 deep
    close(
        volume(&shelled(", walls: [(box.start, 6)]")),
        24000.0 - 36.0 * 26.0 * 14.0,
    );
    // the side at y = 0 5 thick as well: the cavity 23 across
    close(
        volume(&shelled(", walls: [(box.start, 6), (box.side(plan.o[0]), 5)]")),
        24000.0 - 36.0 * 23.0 * 14.0,
    );
    // a thinner wall than the rest
    close(
        volume(&shelled(", walls: [(box.side(plan.o[0]), 1)]")),
        24000.0 - 36.0 * 27.0 * 18.0,
    );
}

#[test]
fn outward_walls_grow_by_their_own() {
    // outside the skin: the box stays the cavity, each wall added outside it
    let src = format!("{BOX}cup = shell(2, open: box.end, out: true, walls: [(box.start, 4)])\n");
    close(volume(&src), 44.0 * 34.0 * 24.0 - 24000.0);
}

#[test]
fn a_wall_must_be_more_than_nothing() {
    for w in ["0", "-1"] {
        let src = shelled(&format!(", walls: [(box.start, {w})]"));
        let kinds: Vec<_> = run(&src).errors.iter().map(Error::kind).collect();
        assert_eq!(kinds, ["BadValue"], "{w}");
    }
    let src = shelled(", walls: [box.start]");
    let kinds: Vec<_> = run(&src).errors.iter().map(Error::kind).collect();
    assert_eq!(kinds, ["WrongType"]);
}

//! Saved exploded views: `NAME = explode((OCC, DIR, D), ..)` read into the
//! assembly's views, written back as the app writes them, refused when malformed, and drawn by
//! name in a drawing (`base_view(.., explode: "NAME")`), a name it lacks a typed warning.

use forge_lang::drawing::regen;
use forge_lang::{Options, Run};
use std::path::{Path, PathBuf};

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("explode-{name}"));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
";
const PIN: &str = "sketch s(on: xy) {
  c = circle((0, 0), 4)
}
pin = extrude(s.c, 20)
";
const TOP: &str = "assembly

base = part(\"plate.fg\", ground: true)
peg = part(\"pin.fg\", at: pose(at: (0, 0, 5)), ground: true)
peg2 = part(\"pin.fg\", at: pose(at: (10, 0, 5)), ground: true)
service = explode((peg, Z, 40), ([peg, peg2], -X, 15))
";

fn project(tag: &str) -> PathBuf {
    let d = dir(tag);
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("pin.fg"), PIN).unwrap();
    std::fs::write(d.join("top.fg"), TOP).unwrap();
    d
}

#[test]
fn a_view_is_read_with_its_steps_and_written_back() {
    let d = project("read");
    let r = run_in(&d, TOP);
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    let v = &r.asm.as_ref().unwrap().more.explodes;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].name, "service");
    assert_eq!(v[0].steps.len(), 2);
    assert_eq!(v[0].steps[0].occs, ["peg"]);
    assert_eq!(v[0].steps[0].along, [0.0, 0.0, 1.0]);
    assert_eq!(v[0].steps[0].by, 40.0);
    assert_eq!(v[0].steps[1].occs, ["peg", "peg2"]);
    assert_eq!(v[0].steps[1].along, [-1.0, 0.0, 0.0]);
    // the app's text for it is the document's
    assert_eq!(
        v[0].text(),
        "service = explode((peg, Z, 40), ([peg, peg2], -X, 15))"
    );
    let at = forge_lang::explode::manual_at(&v[0], &["base", "peg", "peg2"], 1.0);
    assert_eq!(at, [[0.0; 3], [-15.0, 0.0, 40.0], [-15.0, 0.0, 0.0]]);
}

#[test]
fn a_malformed_view_is_refused() {
    let d = project("bad");
    let kind = |s: &str| {
        let r = run_in(
            &d,
            &TOP.replace("service = explode((peg, Z, 40), ([peg, peg2], -X, 15))", s),
        );
        r.errors.first().map(|e| e.kind())
    };
    assert_eq!(kind("v = explode()"), Some("MissingArg"));
    assert_eq!(kind("v = explode((peg, Z))"), Some("WrongType"));
    assert_eq!(kind("v = explode((peg, (0, 0, 0), 4))"), Some("BadValue"));
    assert_eq!(kind("v = explode(peg)"), Some("WrongType"));
    assert_eq!(kind("v = explode((\"peg\", Z, 4))"), Some("WrongType"));
}

#[test]
fn a_drawing_draws_a_saved_view_by_name() {
    let d = project("drawing");
    let drawing = |explode: &str| {
        let src = format!(
            "drawing\nc = assembly(\"top.fg\")\ns = sheet(\"C\")\nv = base_view(c, sheet: s, dir: \"front\", explode: {explode}, at: (200, 200))\n"
        );
        regen::make(&src, &d)
    };
    let peg = |dr: &regen::Drawing| {
        let v = dr.view("v").unwrap();
        let k = dr.models[v.model]
            .model
            .paths
            .iter()
            .position(|p| p == "peg")
            .unwrap();
        v.insts.iter().find(|i| i.2 == k).unwrap().1.origin
    };
    let home = drawing("0");
    assert!(home.ok(), "{:?}", home.errors);
    let apart = drawing("\"service\"");
    assert!(apart.ok(), "{:?}", apart.errors);
    let (a, b) = (peg(&home), peg(&apart));
    assert!(
        (b.z - a.z - 40.0).abs() < 1e-6 && (b.x - a.x + 15.0).abs() < 1e-6,
        "{a:?} {b:?}"
    );
    // a name the assembly lacks: a warning naming the ones it has, drawn by the automatic plan
    let none = drawing("\"servise\"");
    assert!(none.ok());
    let w = none.errors.iter().find(|e| e.warning).expect("a warning");
    assert!(
        format!("{:?}", w.problem).contains("it has service"),
        "{:?}",
        w.problem
    );
}

//! Assembly cuts: `NAME = cut(TOOL, through: [..])` takes the tool occurrence's solid out of each
//! occurrence it goes through, where the solve put them; the part files and the BOM are as they
//! were, the cut is an assembly feature, and a malformed cut is refused.

use forge_lang::{Options, Run};
use std::path::{Path, PathBuf};

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("asm-cuts-{name}"));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn run_in(d: &Path, src: &str) -> Run {
    let opts = Options {
        dir: Some(d.to_path_buf()),
        render: true,
        ..Options::default()
    };
    forge_lang::run(src, opts, Default::default()).0
}

const PLATE: &str = "sketch s(on: xy) {
  r = rect(corner: (-20, -20), size: (40, 40))
}
plate = extrude(s, 5)
";
/// A 10 x 10 x 30 bar: the cutter.
const BAR: &str = "sketch s(on: xy) {
  r = rect(corner: (-5, -5), size: (10, 10))
}
bar = extrude(s, 30)
";

const TOP: &str = "assembly

a = part(\"plate.fg\", ground: true)
b = part(\"plate.fg\", at: pose(at: (100, 0, 0)), ground: true)
cutter = part(\"bar.fg\", at: pose(at: (0, 0, -10)), ground: true, reference: true)
notch = cut(cutter, through: [a])
";

fn project(tag: &str) -> PathBuf {
    let d = dir(tag);
    std::fs::write(d.join("plate.fg"), PLATE).unwrap();
    std::fs::write(d.join("bar.fg"), BAR).unwrap();
    d
}

fn volume(b: &forge_topo::Body) -> f64 {
    forge_topo::mass::mass(b).unwrap().volume
}

#[test]
fn the_tool_comes_out_of_what_it_goes_through_only() {
    let d = project("through");
    let r = run_in(&d, TOP);
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    let a = r.asm.as_ref().unwrap();
    assert_eq!(a.more.cuts, [("notch".to_string(), vec!["a".to_string()])]);
    let body = |occ: &str| {
        let k = a.occurrences.iter().position(|o| o.0 == occ).unwrap();
        a.parts[a.occ_part[k].unwrap()].clone()
    };
    // 40 x 40 x 5 less the bar's 10 x 10 through it; b untouched
    assert!(
        (volume(&body("a")) - (8000.0 - 500.0)).abs() < 1e-6,
        "{}",
        volume(&body("a"))
    );
    assert!((volume(&body("b")) - 8000.0).abs() < 1e-6);
    // the BOM keeps the plate, twice; the cutter is a reference, out of it
    assert_eq!(a.bom, [("plate.fg".to_string(), 2)]);
    // the cut is an assembly feature
    assert!(r.feats.iter().any(|f| f.id == "notch" && f.kind == "cut"));
    // the drawn assembly is the cut one
    assert!(a.draw.iter().any(|(b, _)| (volume(b) - 7500.0).abs() < 1e-6));
}

#[test]
fn a_part_files_own_cut_is_still_the_feature() {
    // no `through:`: the part feature, in a part file
    let d = project("feature");
    let src = "sketch s(on: xy) {\n  r = rect(corner: (0, 0), size: (10, 10))\n}\nb = extrude(s, 5)\nsketch t(on: b.end) {\n  c = circle((5, 5), 2)\n}\nh = cut(t.c, 5)\n";
    let r = run_in(&d, src);
    assert!(
        r.ok(),
        "{:?}",
        r.errors.iter().map(|e| e.text()).collect::<Vec<_>>()
    );
    assert!(r.asm.is_none());
}

#[test]
fn a_cut_through_its_own_tool_or_a_non_occurrence_is_refused() {
    let d = project("bad");
    let first = |s: &str| {
        let r = run_in(&d, &TOP.replace("notch = cut(cutter, through: [a])", s));
        r.errors.first().map(|e| e.kind())
    };
    assert_eq!(
        first("notch = cut(cutter, through: [a, cutter])"),
        Some("BadValue")
    );
    assert_eq!(first("notch = cut(cutter, through: [\"a\"])"), Some("WrongType"));
}
